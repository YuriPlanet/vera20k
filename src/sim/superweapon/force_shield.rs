//! The Force Shield's launch: `SuperClass::Launch @ 0x006CC390` case 10
//! (`0x006CD072..0x006CD2EB`).
//!
//! A charged Super builds `[General] ForceShieldInvokeAnim=` over the cell,
//! arms its fade countdown (`SuperClass+0x50`, `ForceShieldDuration=` less
//! `ForceShieldPlayFadeSoundTime=`) at the cell's deck coordinate (`+0x54`),
//! plays its type's `StartSound=`, blacks out its house for
//! `ForceShieldBlackoutDuration=`, then walks `BuildingClass::Array` from its
//! end. Each building whose owner counts the launching house as an ally
//! (`HouseClass::IsAlliedWith @ 0x004F9A50`, asked of the owner,
//! `0x006CD221..0x006CD235`) and that lies [`within_radius`] gets
//! BuildingClass's IronCurtain (`0x00457C90`, which also defuses a planted
//! C4) with the duration, the house and the Force Shield byte. Neither its
//! health nor its limbo is tested. SuperClass::AI plays the
//! type's `SpecialSound=` where the countdown was armed once it runs out
//! (`super::SuperWeaponInstance::step_fade`). The local player's tail
//! (`0x006CD2B7..0x006CD2DC`) clears the selected Super and drops the queued
//! `EVA_ForceShieldReady` line; the app does both from the launch event.
//!
//! With Ares on the walk is the one of its Protect handler (`super::protect`):
//! each building with a cell in a circle of `ForceShieldRadius=` cells, whose
//! owner the launching house counts as an ally, that is not being warped away.
//!
//! Evidence: `tools/superweapon_oracle.py` sections `force_shield_launch` and
//! `super_fade` (Unicorn on gamemd.exe), replayed in `force_shield_tests.rs`.
//!
//! Ledger: no RNG draws and no detach calls. Timer writes: the house's
//! blackout (`0x0050BC90`); each shielded building's curtain
//! (`TechnoClass::IronCurtain @ 0x0070E2B0`, `+0x18C`) and the C4 timer a
//! planted building's IronCurtain resets (`+0x528`); the Super's countdown
//! (`+0x50`).
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, map/houses, sim/superweapon/invulnerability,
//!   sim/movement/ground_pose, sim/power_system, sim/game_entity, sim/world,
//!   util/native_x87.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

#[cfg(all(test, tests_sim_superweapon))]
#[path = "force_shield_tests.rs"]
mod tests;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::invulnerability::{InvulnKind, techno_iron_curtain};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{FrameEffects, SimSoundEvent};

/// The coordinates the walk skips (`0x006CD1C8..0x006CD1FF`): `0x00B0C020`,
/// zeroed by its static initializer `0x006CADC0`, and `0x00B0C070`, which
/// `0x006CADE0` sets to cell (0, 0)'s centre at level 0.
const WALK_SENTINELS: [[i32; 3]; 2] = [[0, 0, 0], [128, 128, 0]];

/// Launch the Force Shield at (target_rx, target_ry) for `owner`'s Super of
/// type `sw_type`. ClickFire has admitted the charged Super (`+0x6F`,
/// `0x006CD072`).
pub(crate) fn launch(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    sw_type: InternedId,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let general = &rules.general;
    let frame = session.binary_frame();

    // `0x006CD07D..0x006CD130`: the anim 5 leptons over the deck coordinate.
    let deck @ [x, y, z] = super::deck_coords(resolved_terrain.as_ref(), (target_rx, target_ry));
    let _ = super::spawn_super_anim(
        object_placement_scope_depth,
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
        &mut *resolved_terrain,
        shared_cell_dummy,
        &mut *overlay_grid,
        &mut *smudge_grid_slot,
        &mut *dirty_cells,
        &mut *alpha_shapes,
        rules,
        &general.force_shield_invoke_anim,
        [x, y, z.wrapping_add(super::INVOKE_ANIM_Z_LIFT_LEPTONS)],
    );

    // `0x006CD135..0x006CD162`: the countdown and where its sound plays.
    if let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) {
        instance.arm_fade(
            general
                .force_shield_duration
                .wrapping_sub(general.force_shield_fade_sound_time),
            deck,
        );
    }

    // Launch6CD16B..6CD176: StartSound at the original deck, before
    // blackout/curtain callbacks can change client listener admission.
    if rules
        .super_weapon(interner.resolve(sw_type))
        .is_some_and(|sw| sw.start_sound.is_some())
    {
        sounds.emit(SimSoundEvent::SuperWeaponActivation {
            sw_type,
            world: crate::sim::anim_class::AnimWorldCoord { x, y, z },
        });
        frame_effects.flush_sound(
            || {
                client_world(
                    session,
                    &*interner,
                    houses,
                    alliances,
                    fog,
                    resolved_terrain.as_ref(),
                    &substrate.entities,
                    &*sounds,
                    &*super_weapons,
                )
            },
            rules,
        );
    }

    // `0x006CD17B..0x006CD18B` calls the shared House50BC90 replacement
    // setter, even when its duration is shorter than the previous outage.
    // The native owner House already exists; Rust's derived power entry may
    // still be lazy. The setter takes the signed duration.
    if houses.contains_key(&owner) {
        power_states
            .house_mut(owner)
            .start_blackout(frame, general.force_shield_blackout_duration);
    }

    let terrain = resolved_terrain.as_ref();
    let shielded = if rules.ares() {
        super::protect::area_technos(
            &substrate.occupancy,
            &substrate.entities,
            terrain_objects,
            terrain,
            (general.force_shield_radius as f32, -1),
            (target_rx, target_ry),
        )
        .into_iter()
        .filter(|&id| {
            substrate
                .entities
                .get_with_status(id)
                .is_some_and(|(object, status)| {
                    object.category().is_structure()
                        && !object.chrono_warp_latch()
                        && !status.is_warped_out()
                        && alliances.is_allied(&*interner, owner, object.owner())
                })
        })
        .collect()
    } else {
        // BuildingClass::Array holds the buildings in construction order.
        let ground = crate::sim::projectile::cell_ground_coord(terrain, target_rx, target_ry);
        let centre = [ground.x, ground.y, ground.z];
        let (ids, buildings): (Vec<u64>, Vec<(bool, [i32; 3])>) = substrate
            .entities
            .values_with_status()
            .filter(|(building, _)| building.category().is_structure())
            .map(|(building, status)| {
                let allied = alliances.is_allied(&*interner, building.owner(), owner);
                let coords = crate::sim::movement::ground_pose::object_get_coords(
                    building,
                    status.on_bridge(),
                    terrain,
                );
                (
                    building.stable_id(),
                    (allied, [coords.x, coords.y, coords.z]),
                )
            })
            .unzip();
        walk(centre, general.force_shield_radius, &buildings)
            .into_iter()
            .map(|index| ids[index])
            .collect::<Vec<_>>()
    };
    for &id in &shielded {
        if let Some(building) = substrate.entities.get_mut(id) {
            let object = interner.object_type(building.type_ref(), rules);
            techno_iron_curtain(
                building,
                object,
                frame,
                general.force_shield_duration,
                InvulnKind::ForceShield,
                rules.ares(),
            );
        }
    }

    // `StartSound=` (`0x006CD176`) plays at the deck coordinate
    // `0x006CD07D..0x006CD0D3` built.
    let [x, y, z] = deck;
    sounds.emit(super_weapons.launched_event(
        owner,
        sw_type,
        crate::sim::anim_class::AnimWorldCoord { x, y, z },
    ));

    log::info!(
        "ForceShield launched at ({}, {}) by '{}', {} buildings shielded",
        target_rx,
        target_ry,
        houses.display_name(owner, interner),
        shielded.len()
    );

    true
}

/// The walk (`0x006CD190..0x006CD2B1`) from the cell's centre (its
/// GetCoords, vt+0x48, without the deck) over BuildingClass::Array, given
/// for each building whether its owner counts the launching house as an ally
/// and its GetCoords: the indexes it shields, from the array's end. A centre
/// among [`WALK_SENTINELS`] shields nothing.
fn walk(centre: [i32; 3], radius_cells: i32, buildings: &[(bool, [i32; 3])]) -> Vec<usize> {
    if WALK_SENTINELS.contains(&centre) {
        return Vec::new();
    }
    (0..buildings.len())
        .rev()
        .filter(|&index| {
            let (allied, coords) = buildings[index];
            allied && within_radius(centre, coords, radius_cells)
        })
        .collect()
}

/// The walk's distance test (`0x006CD1C2..0x006CD289`):
/// `CoordStruct::Distance3D @ 0x0041C380` of the centre less a building's
/// GetCoords (`0x0041C230`) below `ForceShieldRadius=` cells (`SHL 8`; a
/// signed `JGE` skips the building).
fn within_radius(centre: [i32; 3], coords: [i32; 3], radius_cells: i32) -> bool {
    crate::util::native_x87::distance_3d_leptons(centre, coords) < radius_cells.wrapping_shl(8)
}

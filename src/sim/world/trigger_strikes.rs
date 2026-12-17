//! TAction95/96's direct missiles. Projectile construction, flight, impact
//! and retirement stay with the existing combat owners.

use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_bullet_warning;
use crate::sim::cell_kernel::{CellCoordinate, cell_center};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::{FiredBullet, RAD_NO_ATTACKER};
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{deck_surface_z, query_ground_height};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{ProjectileCoord, ProjectilePayload, ProjectileTarget};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::util::native_x87::NativeF64Bits;

impl super::Simulation {
    /// [`trigger_chemical_strike`] at `waypoint` in this world.
    #[cfg(any(test, feature = "test-support"))]
    pub fn trigger_chemical_strike_for_test(&mut self, rules: &RuleSet, waypoint: i32) -> bool {
        trigger_chemical_strike(
            self.playfield_bounds,
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &mut self.native_unique_ids,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            rules,
            waypoint,
        )
    }
}

/// Execute96 -> ChemMissileAtWP6E38F0..6E3B13, Steam gamemd.
/// Literal ChemLauncher (773030 only finds an already allocated type),
/// null firer, speed20/Bright=false, ground+structural bridge target.
/// Map586AC0's non-inset LocalSize edge supplies launch XY, Z=0.
/// Unlike 95, this caller never assigns Bullet+130's Weapon pointer.
/// Fire's return is ignored; failed Bullet construction returns false.
/// Missing safe prerequisites return false instead of native unchecked
/// dereferences. All flight/RNG/damage/timer/cleanup use combat owners.
pub fn trigger_chemical_strike(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    waypoint: i32,
) -> bool {
    let Some(cell) = session.waypoint_cell(waypoint) else {
        return false;
    };
    let Some(location) = direct_strike_coord(terrain, cell) else {
        return false;
    };
    let Some(bounds) = playfield_bounds else {
        return false;
    };
    let edge = crate::map::playfield::playfield_edge_cell(
        bounds,
        ((location.x / 256) as i16, (location.y / 256) as i16),
        false,
    );
    let Some(weapon) = rules.weapon("ChemLauncher") else {
        return false;
    };
    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return false;
    };
    let Some(projectile) = rules.weapon_projectile(weapon) else {
        return false;
    };
    let target = direct_strike_target(terrain, location);
    let payload = ProjectilePayload::new(
        weapon.damage,
        interner.intern(&warhead.id),
        Some(interner.intern(&projectile.id)),
        false,
    );
    let origin = ProjectileCoord::new(
        i32::from(edge.0) * 256 + 128,
        i32::from(edge.1) * 256 + 128,
        0,
    );
    // Fixed native expressions6E3A18..6E3AC5: pitch BF19222D989F5E57,
    // yaw3FF921C90FE8FBDA, scale100 at7E2AC0. Executed using the
    // existing nuke_strike_dispatch_case/Emu transport with Execute96,
    // real586AC0/46B050/4CACB0/4CAD00; nine controls give these double
    // stores. Keep the tiny X rather than rounding it to (0,100,0).
    let velocity = crate::sim::projectile::ProjectileVelocity::from_native([
        NativeF64Bits::from_bits(0x3d0b_9360_0000_0000),
        NativeF64Bits::from_bits(0x4059_0000_0000_0000),
        NativeF64Bits::from_bits(0),
    ]);
    let stable_id = substrate.allocate_stable_id();
    let native_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    if let Some(bullet) = FiredBullet::launched(
        &substrate.entities,
        &*interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        native_id,
        RAD_NO_ATTACKER,
        target,
        payload,
        20,
        origin,
        velocity,
    ) {
        // Fire is this strike's last act: left for the world caller
        // ([`CallFollowUp::AdmitBullet`]), which makes it when its
        // call returns.
        substrate
            .call_follow_ups
            .admit_bullet(interner, weapon, stable_id, bullet);
    }
    true
}

/// Steam gamemd, Execute95 at6DD9DA ->6E3410..6E35E2.
/// Uses the literal NukePayload, not a Super or the numeric action value.
/// Constructor speed50/Bright=false, height+20000 and velocity scale-100
/// are independent of Weapon.Speed and BulletType.DetonationAltitude.
/// Native execution and limits: trigger_nuke_strike.{json,meta.json} in
/// tools/spatial_oracle/ (producer: trigger_action_values --nuke-strike).
///
/// No separate timer, RNG or detach owner: construction/Fire admission,
/// Bullet AI, NUKEBALL wait and detonation use the existing owners.
/// Missing safe inputs return false; original unchecked accesses on
/// malformed rules or missing waypoints are outside the comparison.
pub(crate) fn trigger_nuke_strike(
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
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    waypoint: i32,
) -> bool {
    let Some(cell) = session.waypoint_cell(waypoint) else {
        return false;
    };
    launch_nuke_payload_at_cell(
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
        cell,
        Some(50),
        None,
    )
    .is_some()
}

/// Shared descending NukePayload construction for Execute95 6E3410 and
/// one-time Super Launch6CDA88..6CDCB3. The former overrides speed50;
/// the latter uses Weapon.Speed and constructs a House-owned PSIWARN
/// attached to the new bullet before Fire. Both use null bullet owner,
/// Bright=false, structural bridge100, height20000 and scale-100.
/// Returns the strike coordinate on a launch: the one-time Super's
/// DigSound plays there (6CDCAE). SetWeaponType (46B260, write through
/// ECX at 46B264) dereferences the bullet before the later test at 6CDB93.
pub(crate) fn launch_nuke_payload_at_cell(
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
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    cell: (i16, i16),
    speed_override: Option<i32>,
    warning_house: Option<InternedId>,
) -> Option<DriveCoord> {
    let location = direct_strike_coord(resolved_terrain.as_ref(), cell)?;
    let weapon = rules.weapon("NukePayload")?;
    let warhead = rules.weapon_warhead(weapon)?;
    // 6E34D3's Map565730 looks up world XY again. Preserve truncation
    // and the retained Dummy rather than assuming the packed waypoint
    // is always the CellClass that becomes the Bullet's target.
    let target = direct_strike_target(resolved_terrain.as_ref(), location);
    let payload = ProjectilePayload::new(
        weapon.damage,
        interner.intern(&warhead.id),
        weapon.projectile.as_deref().map(|id| interner.intern(id)),
        false,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    let stable_id = substrate.allocate_stable_id();
    let native_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    if let Some(owner) = warning_house {
        //43B5E0 uses the target Cell's GetCoords, not this producer's
        //raised bridge coordinate. The House belongs to the warning;
        //the bullet keeps its original null source/firer House.
        let coord = match target {
            ProjectileTarget::Cell { rx, ry } => {
                crate::sim::projectile::cell_ground_coord(resolved_terrain.as_ref(), rx, ry)
            }
            ProjectileTarget::DummyCell => crate::sim::projectile::dummy_cell_ground_coord(
                &effective_shared_cell_dummy(resolved_terrain.as_ref(), shared_cell_dummy),
            ),
            _ => unreachable!("direct nuke target is a Cell"),
        };
        spawn_bullet_warning(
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
            &mut *waves,
            &mut *resolved_terrain,
            shared_cell_dummy,
            &mut *overlay_grid,
            &mut *smudge_grid_slot,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            crate::rules::effect_asset_catalog::PSI_WARNING_ANIM,
            crate::sim::anim_class::AnimWorldCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            },
            stable_id,
            owner,
            None,
        );
    }
    let origin = ProjectileCoord::new(location.x, location.y, location.z.wrapping_add(20000));
    // Double7EDA88 is -100. The shared table/pitch kernel also serves
    // the silo and NukeMaker, whose callers pass different scales.
    let velocity = crate::sim::projectile::launch::missile_launch_velocity(
        NativeF64Bits::from_bits(0xc059_0000_0000_0000),
    );
    if let Some(bullet) = FiredBullet::launched(
        &substrate.entities,
        &*interner,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        rules,
        native_id,
        RAD_NO_ATTACKER,
        target,
        payload,
        speed_override.unwrap_or(weapon.speed),
        origin,
        velocity,
    ) {
        // Fire is this drop's last act: left for the world caller
        // ([`CallFollowUp::AdmitBullet`]), which makes it when its
        // call returns.
        substrate
            .call_follow_ups
            .admit_bullet(interner, weapon, stable_id, bullet);
    }
    // 6E35D1 returns true independently of Fire's Boolean result.
    Some(location)
}

/// Shared coordinate setup in 95's6E3446..6E3495 and 96's6E3917..6E3975.
/// Ground578080 and packed lookup5657A0 remain separate, in that order.
/// These callers test structural bit100 alone (camera uses100/400).
fn direct_strike_coord(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> Option<DriveCoord> {
    let cells = NativeCellQuery::canonical(terrain?);
    let centre = cell_center(
        CellCoordinate {
            x: i32::from(cell.0),
            y: i32::from(cell.1),
        },
        0,
    );
    let mut location = DriveCoord {
        x: centre.x,
        y: centre.y,
        z: 0,
    };
    location.z = query_ground_height(&cells, location)
        .expect("direct strike ground query requires a supported native slope");
    let target = cells.lookup(cell);
    if cells.flags(target) & 0x100 != 0 {
        location.z = deck_surface_z(&cells, target, location.z);
    }
    Some(location)
}

/// Both callers re-query Map565730 with the world XY after Weapon lookup;
/// signed division, aliases and retained Dummy belong to NativeCellQuery.
fn direct_strike_target(
    terrain: Option<&ResolvedTerrainGrid>,
    location: DriveCoord,
) -> ProjectileTarget {
    let cells = NativeCellQuery::canonical(terrain.expect("strike terrain"));
    match cells.lookup_world(location.x, location.y) {
        NativeCellIdentity::Real(index) => {
            let (x, y) = cells.coord(NativeCellIdentity::Real(index));
            ProjectileTarget::Cell {
                rx: x as u16,
                ry: y as u16,
            }
        }
        NativeCellIdentity::Dummy => ProjectileTarget::DummyCell,
    }
}

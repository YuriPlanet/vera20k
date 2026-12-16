// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Narrow-component Phase 4a projectile flight, collision, and read-only AoE collection.
//!
//! Splits per-frame projectile visits into:
//! 1. [`compute_bullet_batch`]: read-only computation across workers over narrow
//!    component and map borrows inside `SharedCellDummy::detached_stamps`, running
//!    [`Projectile::begin_ai_visit_local`] and [`Projectile::advance_after_head_local`]
//!    on a local copy of each eligible projectile. When a projectile detonates or
//!    expires cleanly, the worker keeps the stepped state and also pre-collects
//!    read-only area damage receivers for ordinary non-map-mutating detonations.
//! 2. [`apply_pure_bullet_batch`]: deterministic commit of pure in-flight updates
//!    into [`ProjectileStore`], returning the remaining prepared detonations/expiries
//!    and exotic deferred ids in exact active-object order.
//!
//! ## Dependency rules
//! - Part of `sim/combat/`; takes only narrow component/map borrows and never
//!   names `Simulation`.
//! - Every worker flight and area query runs inside
//!   `SharedCellDummy::detached_stamps`; any bullet that stamps the fallback
//!   dummy cell (or directly targets `ProjectileTarget::DummyCell`) falls back to
//!   [`BulletPlan::Deferred`].

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::combat::combat_aoe::{
    AoEAirImpact, AoEDamageOrigin, AoEReadContext, AreaDamageKey, PreparedArea,
    TerrainCollectionView, collect_area_read_only,
};
use crate::sim::combat::detonation_anim::projectile_impact_cell;
use crate::sim::combat::world_receiver::planned_detonation_house;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::{
    NukeImpactContext, Projectile, ProjectileDetonation, ProjectileDetonationReason,
    ProjectileStore, ProjectileTarget, SpecialDetonationAction, SpecialDetonationFlags,
    SpecialDetonationTarget, projectile_special_detonation_action,
};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::type_handle_table::ResolvedRuleHandles;
use crate::sim::world::ProjectileCollisionWorld;
use crate::util::lepton::LEPTONS_PER_LEVEL;

/// Read-only narrow-component view consumed by [`compute_bullet_batch`].
pub(crate) struct ParallelBulletView<'a> {
    pub(crate) projectiles: &'a ProjectileStore,
    pub(crate) entities: &'a EntityStore,
    pub(crate) occupancy: &'a OccupancyGrid,
    pub(crate) terrain_objects: &'a TerrainObjectStore,
    pub(crate) interner: &'a StringInterner,
    pub(crate) alliances: &'a HouseAlliances,
    pub(crate) terrain: Option<&'a ResolvedTerrainGrid>,
    pub(crate) overlays: Option<&'a OverlayGrid>,
    pub(crate) overlay_registry: Option<&'a OverlayTypeRegistry>,
    pub(crate) ares_firestorm: &'a FirestormHouses,
    pub(crate) map_size: Option<(i32, i32)>,
    pub(crate) binary_frame: u32,
    pub(crate) module_flight_active: bool,
    pub(crate) rule_handles: Option<ResolvedRuleHandles>,
    pub(crate) scenario_no_damage: bool,
    pub(crate) harvester_immune: bool,
    pub(crate) truce_harvesters: &'a [InternedId],
    pub(crate) rules: &'a RuleSet,
    pub(crate) dummy: &'a SharedCellDummy,
}

/// One projectile stepped to a detonation or expiry on a worker, paired with
/// its pre-step snapshot (to confirm no earlier commit mutated it) and any
/// read-only area receivers gathered ahead for its detonations.
#[derive(Debug)]
pub(crate) struct PreparedBulletTurn {
    before: Projectile,
    updated: Projectile,
    detonations: Vec<ProjectileDetonation>,
    prepared_areas: Vec<Option<PreparedArea>>,
}

impl PreparedBulletTurn {
    /// Whether `stored` still matches the exact projectile the worker read.
    pub(crate) fn matches_stored(&self, stored: &Projectile) -> bool {
        &self.before == stored
    }

    pub(crate) fn into_commit(
        self,
    ) -> (
        Projectile,
        Vec<ProjectileDetonation>,
        Vec<Option<PreparedArea>>,
    ) {
        (self.updated, self.detonations, self.prepared_areas)
    }

    /// Discard pre-collected AoE target lists so commit re-collects live against
    /// updated world occupancy and entity state.
    #[inline]
    pub(crate) fn clear_prepared_areas(&mut self) {
        self.prepared_areas.clear();
    }

    #[cfg(all(test, tests_sim_combat_d_z))]
    pub(crate) fn prepared_areas(&self) -> &[Option<PreparedArea>] {
        &self.prepared_areas
    }
}

/// Deterministic Phase 4a plan for one active projectile id.
// This array is filled in place and nearly every slot is in flight. Inline
// `PureFlight` to avoid an allocation on a worker and a free on the owner
// for every in-flight projectile, and box `PreparedTurn` so detonating metadata
// never bloats every entry.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub(crate) enum BulletPlan {
    /// Projectile is waiting on its `awaited_anim` and mutates no state.
    Waiting,
    /// Pure flight step with zero trailers, detonations, expirations, nukes, or
    /// fallback dummy stamps.
    PureFlight(Projectile),
    /// Flight stepped to a detonation or expiry, with read-only area receivers
    /// gathered ahead when eligible.
    PreparedTurn(Box<PreparedBulletTurn>),
    /// Needs a full serial projectile turn in exact active-object order.
    Deferred,
}

const _: () = assert!(std::mem::size_of::<BulletPlan>() <= std::mem::size_of::<Projectile>() + 16);

/// One non-pure projectile slot remaining after [`apply_pure_bullet_batch`] has
/// committed all pure flights in active-object order.
#[derive(Debug)]
pub(crate) enum BulletPostFlight {
    /// Flight already stepped to detonation or expiry; ready to commit without
    /// re-flying unless an earlier detonation mutated the stored projectile.
    Prepared(u64, Box<PreparedBulletTurn>),
    /// Needs a full serial projectile turn.
    Deferred(u64),
}

impl BulletPostFlight {
    pub(crate) fn id(&self) -> u64 {
        match *self {
            Self::Prepared(id, _) | Self::Deferred(id) => id,
        }
    }
}

/// One detached cell context per worker. Each projectile gets an
/// independent stamp scope and writes one result in registration order.
pub(crate) fn compute_bullet_batch(
    view: &ParallelBulletView<'_>,
    bullet_ids: &[u64],
) -> Vec<BulletPlan> {
    if view.module_flight_active {
        return (0..bullet_ids.len())
            .map(|_| BulletPlan::Deferred)
            .collect();
    }
    crate::sim::parallel::map_indices_with_worker_init(
        bullet_ids.len(),
        || view.dummy.detach(),
        |detached, idx| {
            let (plan, stamped) =
                detached.scope_stamps(|| compute_bullet_one(view, bullet_ids[idx]));
            if stamped { BulletPlan::Deferred } else { plan }
        },
    )
}

fn compute_bullet_one(view: &ParallelBulletView<'_>, id: u64) -> BulletPlan {
    let Some(projectile) = view.projectiles.get(id) else {
        return BulletPlan::Deferred;
    };
    if projectile.target() == ProjectileTarget::DummyCell {
        return BulletPlan::Deferred;
    }
    let projectile_type = projectile
        .payload()
        .projectile_type()
        .and_then(|type_id| view.interner.projectile_type(type_id, view.rules));
    let ares = view.rules.ares();
    // Under Ares, alpha-light updates run at the start of a projectile turn only
    // for projectile types declaring an `AlphaImage=`; other projectiles stay in
    // the batched flight pass.
    if ares && projectile_type.is_some_and(|kind| !kind.alpha_image.is_empty()) {
        return BulletPlan::Deferred;
    }
    if projectile.awaiting_anim() {
        return if projectile.awaited_anim().is_some()
            && !(ares
                && view
                    .interner
                    .warhead_type(projectile.payload().warhead, view.rules)
                    .and_then(|warhead| warhead.ares_rules())
                    .is_some_and(|ares| ares.combat().pre_impact_anim_moves()))
        {
            BulletPlan::Waiting
        } else {
            BulletPlan::Deferred
        };
    }

    let mut local = projectile.clone();
    let head = local.begin_ai_visit_local();
    if projectile_type
        .and_then(|kind| view.projectiles.trailer(&head, kind, view.binary_frame))
        .is_some()
    {
        return BulletPlan::Deferred;
    }

    let source_is_jumpjet = view.entities.get(local.source_id()).is_some_and(|source| {
        view.interner
            .object_type(source.type_ref(), view.rules)
            .is_some_and(|kind| kind.jumpjet)
    });
    let target_is_aircraft = match local.target() {
        ProjectileTarget::Entity(target) => view
            .entities
            .get(target)
            .is_some_and(|entity| entity.category() == EntityCategory::Aircraft),
        _ => false,
    };

    let collision_world = ProjectileCollisionWorld {
        terrain: view.terrain,
        dummy: view.dummy,
        occupancy: view.occupancy,
        entities: view.entities,
        terrain_objects: view.terrain_objects.objects(),
        interner: view.interner,
        alliances: view.alliances,
        overlays: view.overlays,
        rules: view.rules,
        map_size: view.map_size,
        ares_firestorm: view.ares_firestorm,
    };
    let nuke_ball_type = || crate::sim::superweapon::nuke::nuke_ball_type(view.rules);
    let ares_ball = |warhead, nuke_sw| {
        crate::sim::superweapon::nuke::ares_nuke_ball(view.rules, view.interner, warhead, nuke_sw)
    };
    let nuke = NukeImpactContext::new(view.interner, &nuke_ball_type);
    let nuke = if ares {
        nuke.with_ares(&ares_ball)
    } else {
        nuke
    };

    let result = local.advance_after_head_local(
        head,
        view.binary_frame,
        |target, query| collision_world.target_coordinate(target, query),
        view.terrain,
        view.dummy,
        view.rules.general.gravity,
        source_is_jumpjet,
        target_is_aircraft,
        view.rules.general.safety_altitude,
        projectile_type.is_some_and(|kind| kind.degenerates),
        |bullet, candidate, phase| collision_world.collide(bullet, candidate, phase),
        Some(&nuke),
        None,
    );

    if result.ares_firestormed || !result.nuke_impacts().is_empty() {
        return BulletPlan::Deferred;
    }
    if result.detonations.is_empty() && result.expired.is_empty() {
        return BulletPlan::PureFlight(local);
    }

    let prepared_areas = if result.detonations.is_empty() {
        Vec::new()
    } else {
        result
            .detonations
            .iter()
            .map(|detonation| prepare_detonation_area(view, detonation))
            .collect()
    };
    BulletPlan::PreparedTurn(Box::new(PreparedBulletTurn {
        before: projectile.clone(),
        updated: local,
        detonations: result.detonations,
        prepared_areas,
    }))
}

/// Pre-collect read-only area damage receivers for one ordinary detonation.
/// Returns `None` when the detonation does not take ordinary area damage or
/// when collecting its spread could mutate terrain or overlays.
fn prepare_detonation_area(
    view: &ParallelBulletView<'_>,
    detonation: &ProjectileDetonation,
) -> Option<PreparedArea> {
    if view.rules.ares() {
        return None;
    }
    let terrain = view.terrain?;
    let warhead = view
        .interner
        .warhead_type(detonation.payload.warhead, view.rules)?;
    let projectile_type = detonation
        .payload
        .projectile_type()
        .and_then(|kind| view.interner.projectile_type(kind, view.rules));
    let single_detonation = matches!(
        detonation.reason,
        ProjectileDetonationReason::DeathWeapon
            | ProjectileDetonationReason::AttachEffectShot
            | ProjectileDetonationReason::GrindingWeapon
    );
    let clusters = match projectile_type {
        Some(kind) if !kind.airburst_arm(view.rules.phobos()) && !single_detonation => {
            kind.cluster.max(0)
        }
        _ => 1,
    };
    if clusters <= 0 || warhead.webby().is_some() {
        return None;
    }
    let special_target = SpecialDetonationTarget {
        is_unit: match detonation.target {
            ProjectileTarget::Entity(id) => view
                .entities
                .get(id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit),
            ProjectileTarget::Cell { .. }
            | ProjectileTarget::Terrain(_)
            | ProjectileTarget::None
            | ProjectileTarget::DummyCell => false,
        },
    };
    if projectile_special_detonation_action(SpecialDetonationFlags::of(warhead), special_target)
        != SpecialDetonationAction::OrdinaryDamage
    {
        return None;
    }
    let (rx, ry, sub_x, sub_y, z_leptons) = projectile_impact_cell(detonation.impact);
    let damage = detonation.payload.area_damage();
    let source_house =
        planned_detonation_house(view.entities, view.projectiles, detonation, view.rules);
    let origin = AoEDamageOrigin::from((
        detonation.source_id,
        source_house,
        detonation.payload.warhead,
    ));
    let air_impact = AoEAirImpact {
        sub_x,
        sub_y,
        z_leptons,
    };
    let context = AoEReadContext {
        occupancy: Some(view.occupancy),
        terrain: Some(terrain),
        air_impact: Some(air_impact),
        impact_z: z_leptons.div_euclid(LEPTONS_PER_LEVEL as i32),
    };
    let result = collect_area_read_only(
        view.entities,
        context,
        view.overlays,
        view.overlay_registry,
        TerrainCollectionView {
            store: view.terrain_objects,
        },
        (rx, ry),
        damage,
        warhead,
        true,
        view.rules,
        view.interner,
        view.rule_handles,
        origin,
        view.scenario_no_damage,
        view.truce_harvesters.to_vec(),
    )?;
    Some(PreparedArea {
        key: AreaDamageKey {
            cell: (rx, ry),
            air_impact,
            damage,
            origin,
            scenario_no_damage: view.scenario_no_damage,
            harvester_immune: view.harvester_immune,
        },
        result,
    })
}

/// Commit all pure Phase 4a flight updates in exact `bullet_ids` order and
/// return the remaining prepared/deferred projectile slots in the same order.
pub(crate) fn apply_pure_bullet_batch(
    projectiles: &mut ProjectileStore,
    bullet_ids: &[u64],
    plans: Vec<BulletPlan>,
) -> Vec<BulletPostFlight> {
    let mut remaining = Vec::new();
    for (&id, plan) in bullet_ids.iter().zip(plans) {
        match plan {
            BulletPlan::Waiting => {}
            BulletPlan::PureFlight(updated) => projectiles.commit_pure_flight(id, updated),
            BulletPlan::PreparedTurn(prepared) => {
                remaining.push(BulletPostFlight::Prepared(id, prepared));
            }
            BulletPlan::Deferred => remaining.push(BulletPostFlight::Deferred(id)),
        }
    }
    remaining
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::projectile::{
        ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload, ProjectileSpawn,
        ProjectileTrajectory, ProjectileVelocity, ProjectileVisualState, TargetExpiryPolicy,
    };
    use crate::sim::world::{Simulation, effective_shared_cell_dummy, map_size_diamond};

    fn test_spawn(
        origin: ProjectileCoord,
        target: ProjectileTarget,
        initial_target_position: ProjectileCoord,
        wh: crate::sim::intern::InternedId,
        proj_type: crate::sim::intern::InternedId,
        fuse_frames: Option<u16>,
    ) -> ProjectileSpawn {
        ProjectileSpawn {
            native_unique_id: 1,
            line_trail: None,
            flat: false,
            source_id: 0,
            origin,
            target,
            initial_target_position,
            payload: ProjectilePayload::new(50, wh, Some(proj_type), false),
            speed_leptons_per_frame: 40,
            velocity: ProjectileVelocity::new(40, 0, 0),
            trajectory: ProjectileTrajectory::Straight,
            guidance: None,
            visual: ProjectileVisualState::new(0, 0, 0),
            arm_frames: 0,
            fuse_frames,
            ranged_fuse: false,
            tracks_target: false,
            target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
            collision: ProjectileCollisionPolicy::NONE,
        }
    }

    fn bullet_rules() -> RuleSet {
        let rules_ini = clear_ground_ini(
            "[Warheads]\n0=AP\n1=WALLWH\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [WALLWH]\nWall=yes\nCellSpread=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [OverlayTypes]\n0=GASAND\n\
             [GASAND]\nWall=yes\nStrength=10\nArmor=concrete\n\
             [Projectiles]\n0=Cannon\n1=Smoker\n2=Instant\n\
             [Cannon]\nSpeed=40\n\
             [Smoker]\nSpeed=40\nImage=Smoker\n\
             [Instant]\nInviso=yes\n\
             [Animations]\n0=SMOKE\n\
             [Weapons]\n0=105mm\n1=SmokeGun\n2=InstantGun\n\
             [105mm]\nDamage=50\nROF=15\nRange=10\nProjectile=Cannon\nWarhead=AP\nSpeed=40\n\
             [SmokeGun]\nDamage=50\nROF=60\nRange=10\nProjectile=Smoker\nWarhead=AP\nSpeed=40\n\
             [InstantGun]\nDamage=50\nROF=15\nRange=10\nProjectile=Instant\nWarhead=AP\nSpeed=100\n\
             [VehicleTypes]\n0=MTNK\n1=SCOUT\n2=SNIPER\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nPrimary=105mm\nSecondary=SmokeGun\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [SCOUT]\nStrength=30\nArmor=light\nSpeed=6\nROT=5\nPrimary=105mm\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [SNIPER]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nPrimary=InstantGun\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let art_ini = crate::rules::ini_parser::IniFile::from_str(
            "[Smoker]\nTrailer=SMOKE\nSpawnDelay=1\n\
             [SMOKE]\nRate=450\nStart=0\nEnd=4\n",
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .expect("parse bullet rules");
        assert_eq!(
            rules
                .projectile("Smoker")
                .and_then(|p| p.trailer.as_deref()),
            Some("SMOKE")
        );
        rules
    }

    fn make_view<'a>(
        sim: &'a Simulation,
        rules: &'a RuleSet,
        dummy: &'a SharedCellDummy,
    ) -> ParallelBulletView<'a> {
        ParallelBulletView {
            projectiles: &sim.projectiles,
            entities: &sim.substrate.entities,
            occupancy: &sim.substrate.occupancy,
            terrain_objects: &sim.terrain_objects,
            interner: &sim.interner,
            alliances: &sim.house_alliances,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            overlay_registry: Some(rules.overlay_registry()),
            ares_firestorm: &sim.ares_firestorm,
            map_size: map_size_diamond(sim.playfield_bounds(), sim.playfield_size_height()),
            binary_frame: sim.session.binary_frame(),
            module_flight_active: false,
            rule_handles: sim.resolved_rule_handles(),
            scenario_no_damage: sim.session.no_damage(),
            harvester_immune: sim.session.harvester_immune(),
            truce_harvesters: &[],
            rules,
            dummy,
        }
    }

    fn register_test_bullet(sim: &mut Simulation, id: u64, spawn: ProjectileSpawn) {
        sim.projectiles.spawn(id, spawn);
        sim.projectiles
            .get_mut(id)
            .expect("spawned bullet")
            .mark_logic_membership(true);
        sim.substrate
            .logic
            .try_push_for_test(id, crate::sim::world::ObjectKind::Projectile)
            .expect("register bullet in active logic list");
    }

    fn step_one_frame(sim: &mut Simulation, rules: &RuleSet) {
        sim.advance_app_frame(
            &[],
            rules,
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("advance frame");
    }

    #[test]
    fn pure_straight_flight_matches_serial_advance_and_commits_cleanly() {
        let rules = bullet_rules();
        let mut sim_par = rival_arena(&rules, 0x71);
        let mut sim_ser = rival_arena(&rules, 0x71);
        sim_par.interner.cover_types(&rules);
        sim_ser.interner.cover_types(&rules);
        let wh = sim_par.interner.intern("AP");
        let cannon = sim_par.interner.intern("Cannon");
        let _ = sim_ser.interner.intern("AP");
        let _ = sim_ser.interner.intern("Cannon");
        // (16, 16) -> (22, 16) sits squarely inside the (20, 20) SizeDiamond (x+y in 32..38).
        let spawn = test_spawn(
            ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 128),
            ProjectileTarget::Cell { rx: 22, ry: 16 },
            ProjectileCoord::new(22 * 256 + 128, 16 * 256 + 128, 128),
            wh,
            cannon,
            Some(20),
        );
        sim_par.projectiles.spawn(500, spawn);
        sim_ser.projectiles.spawn(500, spawn);

        let dummy_par = effective_shared_cell_dummy(
            sim_par.map.resolved_terrain.as_ref(),
            &sim_par.map.shared_cell_dummy,
        );
        let plans = {
            let view = make_view(&sim_par, &rules, &dummy_par);
            compute_bullet_batch(&view, &[500])
        };
        assert!(matches!(plans[0], BulletPlan::PureFlight(_)));
        let post_flight = apply_pure_bullet_batch(&mut sim_par.projectiles, &[500], plans);
        assert!(post_flight.is_empty());

        let dummy_ser = effective_shared_cell_dummy(
            sim_ser.map.resolved_terrain.as_ref(),
            &sim_ser.map.shared_cell_dummy,
        );
        let head = sim_ser.projectiles.begin_ai_visit(500).unwrap();
        let collision_world = ProjectileCollisionWorld {
            terrain: sim_ser.map.resolved_terrain.as_ref(),
            dummy: &dummy_ser,
            occupancy: &sim_ser.substrate.occupancy,
            entities: &sim_ser.substrate.entities,
            terrain_objects: sim_ser.terrain_objects.objects(),
            interner: &sim_ser.interner,
            alliances: &sim_ser.house_alliances,
            overlays: sim_ser.map.overlay_grid.as_ref(),
            rules: &rules,
            map_size: map_size_diamond(sim_ser.playfield_bounds(), sim_ser.playfield_size_height()),
            ares_firestorm: &sim_ser.ares_firestorm,
        };
        let res = sim_ser
            .projectiles
            .advance_after_head(
                head,
                sim_ser.session.binary_frame(),
                |target, query| collision_world.target_coordinate(target, query),
                sim_ser.map.resolved_terrain.as_ref(),
                &dummy_ser,
                rules.general.gravity,
                false,
                false,
                rules.general.safety_altitude,
                false,
                |bullet, candidate, phase| collision_world.collide(bullet, candidate, phase),
                None,
                None,
            )
            .unwrap();
        assert!(res.detonations.is_empty() && res.expired.is_empty());
        assert_eq!(sim_par.projectiles.get(500), sim_ser.projectiles.get(500));
    }

    #[test]
    fn dummy_target_and_trailing_bullets_defer_while_detonation_prepares() {
        let rules = bullet_rules();
        let mut sim = rival_arena(&rules, 0x72);
        sim.interner.cover_types(&rules);
        let wh = sim.interner.intern("AP");
        let cannon = sim.interner.intern("Cannon");
        let smoker = sim.interner.intern("Smoker");

        // 501: fuse = 0 -> detonates immediately into a PreparedTurn with pre-collected AoE.
        sim.projectiles.spawn(
            501,
            test_spawn(
                ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 128),
                ProjectileTarget::Cell { rx: 20, ry: 16 },
                ProjectileCoord::new(20 * 256 + 128, 16 * 256 + 128, 128),
                wh,
                cannon,
                Some(0),
            ),
        );
        // 502: DummyCell target -> always deferred.
        sim.projectiles.spawn(
            502,
            test_spawn(
                ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 128),
                ProjectileTarget::DummyCell,
                ProjectileCoord::new(20 * 256 + 128, 16 * 256 + 128, 128),
                wh,
                cannon,
                Some(20),
            ),
        );
        // 503: Smoker projectile spawns a trailer -> deferred.
        sim.projectiles.spawn(
            503,
            test_spawn(
                ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 128),
                ProjectileTarget::Cell { rx: 22, ry: 16 },
                ProjectileCoord::new(22 * 256 + 128, 16 * 256 + 128, 128),
                wh,
                smoker,
                Some(20),
            ),
        );

        let dummy = effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let plans = {
            let view = make_view(&sim, &rules, &dummy);
            compute_bullet_batch(&view, &[501, 502, 503])
        };
        match &plans[0] {
            BulletPlan::PreparedTurn(prepared) => {
                assert_eq!(prepared.prepared_areas().len(), 1);
                assert!(prepared.prepared_areas()[0].is_some());
            }
            other => panic!("expected PreparedTurn for ordinary detonation, got {other:?}"),
        }
        assert!(matches!(plans[1], BulletPlan::Deferred));
        assert!(matches!(plans[2], BulletPlan::Deferred));
        let post_flight = apply_pure_bullet_batch(&mut sim.projectiles, &[501, 502, 503], plans);
        assert_eq!(post_flight.len(), 3);
        assert!(matches!(post_flight[0], BulletPostFlight::Prepared(501, _)));
        assert!(matches!(post_flight[1], BulletPostFlight::Deferred(502)));
        assert!(matches!(post_flight[2], BulletPostFlight::Deferred(503)));
    }

    #[test]
    fn awaiting_anim_bullet_waits_while_anim_present_and_defers_when_cleared() {
        let rules = bullet_rules();
        let mut sim = rival_arena(&rules, 0x73);
        sim.interner.cover_types(&rules);
        let wh = sim.interner.intern("AP");
        let cannon = sim.interner.intern("Cannon");
        let spawn = test_spawn(
            ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 128),
            ProjectileTarget::Cell { rx: 20, ry: 16 },
            ProjectileCoord::new(20 * 256 + 128, 16 * 256 + 128, 128),
            wh,
            cannon,
            Some(20),
        );
        sim.projectiles.spawn(601, spawn);
        sim.projectiles.spawn(602, spawn);
        sim.projectiles.set_awaiting_anim_for_test(601, true);
        sim.projectiles.await_anim(601, Some(900));
        sim.projectiles.set_awaiting_anim_for_test(602, true);
        sim.projectiles.await_anim(602, None);

        let dummy = effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let plans = {
            let view = make_view(&sim, &rules, &dummy);
            compute_bullet_batch(&view, &[601, 602])
        };
        assert!(matches!(plans[0], BulletPlan::Waiting));
        assert!(matches!(plans[1], BulletPlan::Deferred));
        let post_flight = apply_pure_bullet_batch(&mut sim.projectiles, &[601, 602], plans);
        assert_eq!(post_flight.len(), 1);
        assert!(matches!(post_flight[0], BulletPostFlight::Deferred(602)));
    }

    #[test]
    fn ares_bullets_run_plain_flight_in_parallel_and_defer_only_alpha_image() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nAres=yes\n\
             [Warheads]\n0=AP\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Projectiles]\n0=Cannon\n1=GlowShell\n\
             [Cannon]\nSpeed=40\n\
             [GlowShell]\nSpeed=40\nAlphaImage=ALPHALGT\n\
             [Weapons]\n0=TestGun\n1=GlowGun\n\
             [TestGun]\nDamage=50\nROF=60\nRange=10\nProjectile=Cannon\nWarhead=AP\nSpeed=40\n\
             [GlowGun]\nDamage=50\nROF=60\nRange=10\nProjectile=GlowShell\nWarhead=AP\nSpeed=40\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nPrimary=TestGun\nSecondary=GlowGun\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("parse ares bullet rules");
        assert!(rules.ares());
        let mut sim = rival_arena(&rules, 0x74);
        sim.interner.cover_types(&rules);
        let wh = sim.interner.intern("AP");
        let cannon = sim.interner.intern("Cannon");
        let glow = sim.interner.intern("GlowShell");
        sim.projectiles.spawn(
            701,
            test_spawn(
                ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 128),
                ProjectileTarget::Cell { rx: 22, ry: 16 },
                ProjectileCoord::new(22 * 256 + 128, 16 * 256 + 128, 128),
                wh,
                cannon,
                Some(20),
            ),
        );
        sim.projectiles.spawn(
            702,
            test_spawn(
                ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 128),
                ProjectileTarget::Cell { rx: 22, ry: 16 },
                ProjectileCoord::new(22 * 256 + 128, 16 * 256 + 128, 128),
                wh,
                glow,
                Some(20),
            ),
        );
        let dummy = effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let plans = {
            let view = make_view(&sim, &rules, &dummy);
            compute_bullet_batch(&view, &[701, 702])
        };
        assert!(matches!(plans[0], BulletPlan::PureFlight(_)));
        assert!(matches!(plans[1], BulletPlan::Deferred));
    }

    #[test]
    fn prepared_turn_detonates_straight_and_inviso_bullets_and_retires_cleanly() {
        let rules = bullet_rules();
        // 1. Multi-tick straight projectile detonating on impact with a live target.
        let mut sim = rival_arena(&rules, 0x75);
        sim.separate_turn_streams(true);
        sim.resolve_type_handles(&rules);
        sim.interner.cover_types(&rules);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 14, 16, 0, &rules)
            .expect("spawn shooter");
        let victim = sim
            .spawn_object("MTNK", "Russians", 16, 16, 0, &rules)
            .expect("spawn victim");
        let wh = sim.interner.intern("AP");
        let cannon = sim.interner.intern("Cannon");
        let victim_pos = ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 0);
        // Start in cell 15 (320 leptons away, airborne at z=100) with speed 160:
        // tick 1 stays in cell 15 in PureFlight; tick 2 enters victim's cell 16
        // and arrives on victim_pos in PreparedTurn.
        let mut spawn = test_spawn(
            ProjectileCoord::new(15 * 256 + 64, 16 * 256 + 128, 100),
            ProjectileTarget::Entity(victim),
            victim_pos,
            wh,
            cannon,
            None,
        );
        spawn.source_id = shooter;
        spawn.ranged_fuse = true;
        spawn.speed_leptons_per_frame = 160;
        spawn.velocity = ProjectileVelocity::new(160, 0, -50);
        register_test_bullet(&mut sim, 801, spawn);

        let dummy = effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let plans_tick1 = {
            let view = make_view(&sim, &rules, &dummy);
            compute_bullet_batch(&view, &[801])
        };
        assert!(
            matches!(plans_tick1[0], BulletPlan::PureFlight(_)),
            "tick 1 of straight flight should stay in PureFlight"
        );
        step_one_frame(&mut sim, &rules);
        assert!(sim.projectiles.get(801).is_some());

        let plans_tick2 = {
            let view = make_view(&sim, &rules, &dummy);
            compute_bullet_batch(&view, &[801])
        };
        match &plans_tick2[0] {
            BulletPlan::PreparedTurn(prepared) => {
                assert_eq!(prepared.prepared_areas().len(), 1);
                let area = prepared.prepared_areas()[0]
                    .as_ref()
                    .expect("standard warhead pre-collects AoE");
                assert!(
                    area.result
                        .receivers
                        .iter()
                        .any(|r| matches!(r, crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(ev) if ev.target_id == victim)),
                    "pre-collected AoE should include the victim"
                );
            }
            other => panic!("expected PreparedTurn for straight detonation, got {other:?}"),
        }

        step_one_frame(&mut sim, &rules);
        assert!(
            sim.projectiles.get(801).is_none(),
            "detonated bullet must retire from ProjectileStore"
        );
        assert!(
            !sim.substrate.logic.contains(801),
            "detonated bullet must retire from LogicVector"
        );
        let victim_hp = sim
            .substrate
            .entities
            .get_with_core(victim)
            .expect("victim survives one 50-damage hit")
            .1
            .health()
            .current();
        assert_eq!(victim_hp, 250, "victim should take exact 50 AP damage");
        // Retaliation: the hit defender acquires the attacker as its target.
        assert_eq!(
            sim.substrate
                .entities
                .attack_target(victim)
                .and_then(|tar| tar.target()),
            Some(crate::sim::combat::TargetKind::Entity(shooter)),
            "victim should retaliate against the attacker"
        );

        // 2. Tick-1 Inviso=yes shot spawned during Phase 3 is batched into Phase 4a
        //    on the same tick, deals damage, and retires cleanly.
        let mut sim_inv = rival_arena(&rules, 0x76);
        sim_inv.separate_turn_streams(true);
        let sniper = sim_inv
            .spawn_object("SNIPER", "Americans", 14, 16, 0, &rules)
            .expect("spawn instant shooter");
        let target = sim_inv
            .spawn_object("MTNK", "Russians", 17, 16, 0, &rules)
            .expect("spawn target");
        sim_inv
            .substrate
            .entities
            .attack_target_mut_for_test(sniper)
            .expect("sniper stored")
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target)));
        let mut hit_frame = None;
        for frame in 0..25 {
            step_one_frame(&mut sim_inv, &rules);
            let hp = sim_inv
                .substrate
                .entities
                .get_with_core(target)
                .expect("target still alive")
                .1
                .health()
                .current();
            if hp < 300 {
                hit_frame = Some((frame, hp));
                break;
            }
        }
        let (_, hp_after) = hit_frame.expect("Inviso=yes shooter must hit target");
        assert_eq!(
            hp_after, 250,
            "Inviso=yes shot should apply exact 50 damage"
        );
        assert!(
            sim_inv.projectiles.is_empty(),
            "Inviso=yes shot batched in Phase 4a must retire on the same tick"
        );

        // 3. Multi-tick projectile fired in Phase 3 is stepped once in Phase 4a
        //    and skipped in the tail loop (exact same launch-tick position as the
        //    serial single-visit path, not double-advanced).
        let run_launch = |turn_streams: bool| {
            let mut sim_launch = rival_arena(&rules, 0x77);
            sim_launch.separate_turn_streams(turn_streams);
            sim_launch.resolve_type_handles(&rules);
            let tank = sim_launch
                .spawn_object("MTNK", "Americans", 12, 16, 0, &rules)
                .expect("spawn tank");
            let far_target = sim_launch
                .spawn_object("MTNK", "Russians", 18, 16, 0, &rules)
                .expect("spawn far target");
            sim_launch
                .substrate
                .entities
                .attack_target_mut_for_test(tank)
                .expect("tank stored")
                .set_for_test(Some(crate::sim::combat::TargetKind::Entity(far_target)));
            for frame in 0..25 {
                step_one_frame(&mut sim_launch, &rules);
                if let Some((&id, bullet)) = sim_launch.projectiles.iter().next() {
                    return (frame, id, bullet.position(), bullet.launch_origin());
                }
            }
            panic!("multi-tick cannon shell should launch and stay in flight");
        };
        let (_, _, pos_par, origin_par) = run_launch(true);
        let (_, _, pos_ser, origin_ser) = run_launch(false);
        assert_eq!(origin_par, origin_ser);
        assert_eq!(
            pos_par, pos_ser,
            "Phase-3 multi-tick projectile must advance once in Phase 4a and not double-step in the tail loop"
        );
    }

    #[test]
    fn simultaneous_detonating_bullets_on_low_hp_target_skip_dead_victim_cleanly() {
        let rules = bullet_rules();

        // Sub-case A: two cell-targeted detonations in the same batch both pre-collect
        // the 30-HP scout. Bullet 1 kills it; bullet 2 commits via PreparedTurn and its
        // pre-collected AoE skips the already-dead victim without panic or double-death.
        {
            let mut sim = rival_arena(&rules, 0x78);
            sim.separate_turn_streams(true);
            sim.interner.cover_types(&rules);
            let scout = sim
                .spawn_object("SCOUT", "Russians", 16, 16, 0, &rules)
                .expect("spawn low-hp scout");
            let wh = sim.interner.intern("AP");
            let cannon = sim.interner.intern("Cannon");
            let impact = ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 0);
            for bullet_id in [901, 902] {
                register_test_bullet(
                    &mut sim,
                    bullet_id,
                    test_spawn(
                        impact,
                        ProjectileTarget::Cell { rx: 16, ry: 16 },
                        impact,
                        wh,
                        cannon,
                        Some(0),
                    ),
                );
            }
            let dummy = effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            );
            let plans = {
                let view = make_view(&sim, &rules, &dummy);
                compute_bullet_batch(&view, &[901, 902])
            };
            for plan in &plans {
                match plan {
                    BulletPlan::PreparedTurn(prepared) => {
                        let area = prepared.prepared_areas()[0]
                            .as_ref()
                            .expect("both bullets pre-collect AoE");
                        assert!(area.result.receivers.iter().any(|r| {
                            matches!(
                                r,
                                crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(ev)
                                    if ev.target_id == scout
                            )
                        }));
                    }
                    other => panic!("expected PreparedTurn, got {other:?}"),
                }
            }
            step_one_frame(&mut sim, &rules);
            assert!(
                sim.substrate.entities.get(scout).is_none(),
                "low-HP scout must be destroyed cleanly"
            );
            assert!(sim.projectiles.get(901).is_none());
            assert!(sim.projectiles.get(902).is_none());
            assert!(!sim.substrate.logic.contains(901));
            assert!(!sim.substrate.logic.contains(902));
        }

        // Sub-case B: two entity-targeted detonations targeting the same 30-HP scout.
        // Bullet 1 kills the scout and expiry updates bullet 2's target; the stored-bullet
        // guard detects the change and completes bullet 2 cleanly with zero double-death.
        {
            let mut sim = rival_arena(&rules, 0x79);
            sim.separate_turn_streams(true);
            sim.interner.cover_types(&rules);
            let scout = sim
                .spawn_object("SCOUT", "Russians", 16, 16, 0, &rules)
                .expect("spawn low-hp scout");
            let wh = sim.interner.intern("AP");
            let cannon = sim.interner.intern("Cannon");
            let impact = ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 0);
            for bullet_id in [911, 912] {
                register_test_bullet(
                    &mut sim,
                    bullet_id,
                    test_spawn(
                        impact,
                        ProjectileTarget::Entity(scout),
                        impact,
                        wh,
                        cannon,
                        Some(0),
                    ),
                );
            }
            step_one_frame(&mut sim, &rules);
            assert!(
                sim.substrate.entities.get(scout).is_none(),
                "low-HP scout must be destroyed cleanly"
            );
            assert!(sim.projectiles.get(911).is_none());
            assert!(sim.projectiles.get(912).is_none());
            assert!(!sim.substrate.logic.contains(911));
            assert!(!sim.substrate.logic.contains(912));
        }
    }

    #[test]
    fn multi_shooter_combat_with_inviso_and_inflight_is_identical_across_thread_counts() {
        let rules = bullet_rules();
        let run_scenario = || -> (Vec<u64>, usize) {
            let mut sim = rival_arena(&rules, 0x7A);
            sim.separate_turn_streams(true);
            let mut attackers = Vec::new();
            let mut defenders = Vec::new();
            for row in 0..6u16 {
                let kind = if row % 2 == 0 { "MTNK" } else { "SNIPER" };
                attackers.push(
                    sim.spawn_object(kind, "Americans", 12, 13 + row, 0, &rules)
                        .expect("spawn attacker"),
                );
                let def_kind = if row % 3 == 0 { "SCOUT" } else { "MTNK" };
                defenders.push(
                    sim.spawn_object(def_kind, "Russians", 17, 13 + row, 0, &rules)
                        .expect("spawn defender"),
                );
            }
            for (&attacker, &defender) in attackers.iter().zip(defenders.iter()) {
                sim.substrate
                    .entities
                    .attack_target_mut_for_test(attacker)
                    .expect("attacker stored")
                    .set_for_test(Some(crate::sim::combat::TargetKind::Entity(defender)));
                sim.substrate
                    .entities
                    .attack_target_mut_for_test(defender)
                    .expect("defender stored")
                    .set_for_test(Some(crate::sim::combat::TargetKind::Entity(attacker)));
            }
            let mut hashes = Vec::with_capacity(45);
            for _ in 0..45 {
                step_one_frame(&mut sim, &rules);
                hashes.push(sim.state_hash());
            }
            let survivors = attackers
                .iter()
                .chain(defenders.iter())
                .filter(|&&id| sim.substrate.entities.get(id).is_some())
                .count();
            (hashes, survivors)
        };

        let mut single_result = None;
        crate::sim::parallel::on_single_worker_for_test(|| {
            single_result = Some(run_scenario());
        });
        let (hashes_1t, survivors_1t) = single_result.expect("single-thread run completed");

        let pool_4t = crate::sim::parallel::worker_pool()
            .num_threads(4)
            .build()
            .expect("build 4-thread pool");
        let (hashes_4t, survivors_4t) = pool_4t.install(run_scenario);

        assert!(
            survivors_1t < 12,
            "scenario must exercise live combat kills (survivors={survivors_1t})"
        );
        assert_eq!(survivors_1t, survivors_4t);
        assert_eq!(
            hashes_1t, hashes_4t,
            "1-thread and 4-thread state hashes must match every frame"
        );
    }

    #[test]
    fn wall_destroying_warhead_skips_readonly_aoe_on_wall_cell_and_matches_live_behavior() {
        let rules = bullet_rules();
        let wall_id = rules
            .overlay_registry()
            .id_for_name("GASAND")
            .expect("GASAND wall overlay");

        let setup = |turn_streams: bool| -> Simulation {
            let mut sim = rival_arena(&rules, 0x7B);
            sim.separate_turn_streams(turn_streams);
            sim.resolve_type_handles(&rules);
            sim.interner.cover_types(&rules);
            let (width, height) = sim
                .map
                .resolved_terrain
                .as_ref()
                .map(|t| (t.width(), t.height()))
                .expect("arena has resolved terrain");
            let grid = sim
                .map
                .overlay_grid
                .get_or_insert_with(|| OverlayGrid::new(width, height));
            grid.place_overlay(16, 16, wall_id, 0);
            let wh = sim.interner.intern("WALLWH");
            let cannon = sim.interner.intern("Cannon");
            let wall_coord = ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 0);
            register_test_bullet(
                &mut sim,
                951,
                test_spawn(
                    wall_coord,
                    ProjectileTarget::Cell { rx: 16, ry: 16 },
                    wall_coord,
                    wh,
                    cannon,
                    Some(0),
                ),
            );
            // Second WALLWH bullet on an open cell far from the wall still pre-collects AoE.
            let open_coord = ProjectileCoord::new(20 * 256 + 128, 20 * 256 + 128, 0);
            register_test_bullet(
                &mut sim,
                952,
                test_spawn(
                    open_coord,
                    ProjectileTarget::Cell { rx: 20, ry: 20 },
                    open_coord,
                    wh,
                    cannon,
                    Some(0),
                ),
            );
            sim
        };

        let mut sim_par = setup(true);
        let mut sim_ser = setup(false);

        let dummy = effective_shared_cell_dummy(
            sim_par.map.resolved_terrain.as_ref(),
            &sim_par.map.shared_cell_dummy,
        );
        let plans = {
            let view = make_view(&sim_par, &rules, &dummy);
            compute_bullet_batch(&view, &[951, 952])
        };
        match &plans[0] {
            BulletPlan::PreparedTurn(prepared) => {
                assert_eq!(prepared.prepared_areas().len(), 1);
                assert!(
                    prepared.prepared_areas()[0].is_none(),
                    "wall-damaging detonation on a wall cell must use live collection"
                );
            }
            other => panic!("expected PreparedTurn for wall detonation, got {other:?}"),
        }
        match &plans[1] {
            BulletPlan::PreparedTurn(prepared) => {
                assert_eq!(prepared.prepared_areas().len(), 1);
                assert!(
                    prepared.prepared_areas()[0].is_some(),
                    "wall-damaging warhead on open ground should still pre-collect AoE"
                );
            }
            other => panic!("expected PreparedTurn for open-ground detonation, got {other:?}"),
        }

        step_one_frame(&mut sim_par, &rules);
        step_one_frame(&mut sim_ser, &rules);
        assert_eq!(
            sim_par.map.overlay_grid.as_ref().unwrap().cell(16, 16),
            sim_ser.map.overlay_grid.as_ref().unwrap().cell(16, 16),
            "wall overlay state after PreparedTurn must match serial live commit"
        );
        assert!(sim_par.projectiles.is_empty());
        assert!(!sim_par.substrate.logic.contains(951));
        assert!(!sim_par.substrate.logic.contains(952));
    }

    #[test]
    fn phase4a_clears_prepared_area_when_earlier_detonation_spawns_vehicle_crew() {
        let rules_ini = clear_ground_ini(
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\n\
             [General]\n\
             AlliedCrew=E1\nSovietCrew=E1\nTechnician=E1\nEngineer=E1\nCrewEscape=100%\n\
             [InfantryTypes]\n0=E1\n\
             [E1]\nStrength=300\nArmor=none\nSpeed=4\nSpeedType=Foot\nMovementZone=Infantry\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=IFV\n\
             [IFV]\nStrength=40\nCost=600\nArmor=light\nSpeed=6\nCrewed=yes\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [Warheads]\n0=SplashWH\n\
             [Projectiles]\n0=ShellProj\n\
             [ShellProj]\nInviso=yes\n\
             [SplashWH]\nCellSpread=2.0\nPercentAtMax=1.0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");

        let setup = |ids: &[u64]| -> (Simulation, u64) {
            let mut sim = rival_arena(&rules, 0xD4_77);
            sim.separate_turn_streams(true);
            sim.resolve_type_handles(&rules);
            sim.interner.cover_types(&rules);
            let veh = sim
                .spawn_object("IFV", "Americans", 16, 16, 0, &rules)
                .expect("spawn crewed vehicle");
            let wh = sim.interner.intern("SplashWH");
            let proj = sim.interner.intern("ShellProj");
            let coord = ProjectileCoord::new(16 * 256 + 128, 16 * 256 + 128, 0);
            for &id in ids {
                register_test_bullet(
                    &mut sim,
                    id,
                    test_spawn(
                        coord,
                        ProjectileTarget::Cell { rx: 16, ry: 16 },
                        coord,
                        wh,
                        proj,
                        Some(0),
                    ),
                );
            }
            (sim, veh)
        };

        // Confirm shell 962 actually starts with a pre-collected PreparedArea
        // before shell 961 spawns the crewman.
        {
            let (sim_check, _) = setup(&[961, 962]);
            let dummy = effective_shared_cell_dummy(
                sim_check.map.resolved_terrain.as_ref(),
                &sim_check.map.shared_cell_dummy,
            );
            let view = make_view(&sim_check, &rules, &dummy);
            let plans = compute_bullet_batch(&view, &[961, 962]);
            match &plans[1] {
                BulletPlan::PreparedTurn(prepared) => {
                    assert!(
                        prepared.prepared_areas()[0].is_some(),
                        "shell 962 must pre-collect AoE before shell 961 runs"
                    );
                }
                other => panic!("expected PreparedTurn for shell 962, got {other:?}"),
            }
        }

        let crew_summary = |sim: &Simulation| -> (usize, i32) {
            let hp: Vec<i32> = sim
                .substrate
                .entities
                .iter_sorted()
                .filter(|(_, e)| sim.interner.resolve(e.type_ref()) == "E1")
                .map(|(id, _)| sim.substrate.entities.health(id).map_or(0, |h| h.current()))
                .collect();
            (hp.len(), hp.iter().sum())
        };

        let (mut sim_one, veh1) = setup(&[961]);
        step_one_frame(&mut sim_one, &rules);
        assert!(sim_one.substrate.entities.get(veh1).is_none());
        let (crew_one, hp_one) = crew_summary(&sim_one);
        assert_eq!(crew_one, 1, "first shell must eject one crewman");
        assert!(
            hp_one > 0,
            "ejected crewman must be alive after shell 1 (hp={hp_one})"
        );

        let (mut sim_two, veh2) = setup(&[961, 962]);
        step_one_frame(&mut sim_two, &rules);
        assert!(sim_two.substrate.entities.get(veh2).is_none());
        let (_crew_two, hp_two) = crew_summary(&sim_two);
        assert!(
            hp_two < hp_one,
            "second Phase 4a shell must invalidate its stale PreparedArea and splash newly ejected crew (hp_one={hp_one}, hp_two={hp_two})"
        );
    }

    #[test]
    fn dead_dying_or_limboed_iron_curtained_unit_never_arms_ic_isolation() {
        let rules_ini = clear_ground_ini(
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=200\nArmor=heavy\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [Warheads]\n0=SplashWH\n\
             [SplashWH]\nCellSpread=2.0\nPercentAtMax=1.0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");
        let make_world = |mutate: fn(&mut Simulation, u64)| -> i32 {
            let mut sim = rival_arena(&rules, 0xD4_88);
            sim.resolve_type_handles(&rules);
            sim.interner.cover_types(&rules);
            let ic_unit = sim
                .spawn_object("MTNK", "Americans", 16, 16, 0, &rules)
                .expect("spawn ic unit");
            let neighbor = sim
                .spawn_object("MTNK", "Russians", 16, 17, 0, &rules)
                .expect("spawn neighbor");
            let mut ic_timer = crate::sim::timer::CdTimer::default();
            ic_timer.start(0, 100);
            sim.substrate
                .entities
                .get_mut(ic_unit)
                .expect("ic entity")
                .set_invulnerability(Some(
                    crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
                        ic_timer,
                        crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
                    ),
                ));
            mutate(&mut sim, ic_unit);
            let wh = sim.interner.intern("SplashWH");
            let mut ic_ev = crate::sim::combat::EntityDamageEvent::area(
                ic_unit,
                50,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                wh,
            );
            ic_ev.near_center_ic_isolation_eligible = true;
            let mut neighbor_ev = crate::sim::combat::EntityDamageEvent::area(
                neighbor,
                50,
                40,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                wh,
            );
            neighbor_ev.near_center_ic_isolation_eligible = true;
            let receivers = [
                crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(ic_ev),
                crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(neighbor_ev),
            ];
            sim.commit_noncombat_aoe_receivers(
                &rules,
                None,
                &receivers,
                &mut crate::sim::world::FrameEffects::empty(),
            );
            sim.substrate
                .entities
                .health(neighbor)
                .map_or(0, |h| h.current())
        };

        // Live IC unit arms isolation and shields its neighbor.
        assert_eq!(make_world(|_, _| {}), 200);
        // Dying IC unit must NOT arm isolation.
        assert_eq!(
            make_world(|sim, id| {
                if let Some((_, status)) = sim.substrate.entities.get_mut_with_status(id) {
                    status.death_mut().begin();
                }
            }),
            150
        );
        // Limboed IC unit must NOT arm isolation.
        assert_eq!(
            make_world(|sim, id| {
                if let Some((_, status)) = sim.substrate.entities.get_mut_with_status(id) {
                    status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
                }
            }),
            150
        );
        // 0-HP IC unit must NOT arm isolation.
        assert_eq!(
            make_world(|sim, id| {
                if let Some(health) = sim.substrate.entities.health_mut(id) {
                    health.set(0);
                }
            }),
            150
        );
    }

    #[test]
    fn phase4a_tracks_airborne_generation_and_clears_prepared_area_on_airborne_removal() {
        let rules_ini = clear_ground_ini(
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\n\
             [AircraftTypes]\n0=ORCA\n\
             [ORCA]\nStrength=20\nArmor=light\nSpeed=12\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=200\nArmor=heavy\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [Warheads]\n0=SplashWH\n\
             [Projectiles]\n0=ShellProj\n\
             [ShellProj]\nInviso=yes\nAA=yes\nAG=yes\n\
             [SplashWH]\nCellSpread=2.0\nPercentAtMax=1.0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");
        let mut sim = rival_arena(&rules, 0xD4_89);
        sim.separate_turn_streams(true);
        sim.resolve_type_handles(&rules);
        sim.interner.cover_types(&rules);

        let air = sim
            .spawn_object("ORCA", "Americans", 16, 16, 0, &rules)
            .expect("spawn aircraft");
        let gen0 = sim.substrate.entities.airborne_generation();
        sim.substrate.entities.set_air_membership(air, Some(0), 1);
        let gen1 = sim.substrate.entities.airborne_generation();
        assert!(
            gen1 > gen0,
            "joining airborne set must advance airborne_generation"
        );

        sim.substrate.entities.set_air_membership(air, Some(0), 1);
        assert_eq!(
            sim.substrate.entities.airborne_generation(),
            gen1,
            "unchanged airborne membership must not spuriously bump airborne_generation"
        );

        sim.substrate.entities.set_air_membership(air, None, 0);
        let gen2 = sim.substrate.entities.airborne_generation();
        assert!(
            gen2 > gen1,
            "leaving airborne set must advance airborne_generation"
        );
    }
}

// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Narrow-component parallel ECS Phase 4a projectile flight & collision probe.
//!
//! Splits per-frame `BulletClass::AI` visits into:
//! 1. [`compute_bullet_batch`]: read-only parallel computation over narrow
//!    component/map borrows (`ProjectileCollisionWorld`) inside
//!    `SharedCellDummy::detached_stamps`, invoking the single-source-of-truth
//!    [`Projectile::begin_ai_visit_local`] + [`Projectile::advance_after_head_local`]
//!    on a local copy of each non-Ares, non-module-motion projectile.
//! 2. [`apply_pure_bullet_batch`]: deterministic commit of pure in-flight
//!    projectiles (no trailer, no detonation, no expiration, no firestorm, no
//!    nuke impact, no dummy stamp) directly into [`ProjectileStore`], returning
//!    only the deferred ids for serial `visit_logic_bullet` in exact
//!    `LogicVector` order.
//!
//! ## Dependency rules
//! - Part of `sim/combat/`; takes only narrow component/map borrows and never
//!   names `Simulation`.
//! - Every parallel collision/target probe executes inside
//!   `SharedCellDummy::detached_stamps`; any bullet that stamps the fallback
//!   Dummy (or directly targets `ProjectileTarget::DummyCell`) falls back to
//!   [`BulletPlan::Deferred`].

use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::{NukeImpactContext, Projectile, ProjectileStore, ProjectileTarget};
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::world::ProjectileCollisionWorld;

/// Read-only narrow-component view consumed by [`compute_bullet_batch`].
pub(crate) struct ParallelBulletView<'a> {
    pub(crate) projectiles: &'a ProjectileStore,
    pub(crate) entities: &'a EntityStore,
    pub(crate) occupancy: &'a OccupancyGrid,
    pub(crate) terrain_objects: &'a BTreeMap<u64, TerrainObjectState>,
    pub(crate) interner: &'a StringInterner,
    pub(crate) alliances: &'a HouseAlliances,
    pub(crate) terrain: Option<&'a ResolvedTerrainGrid>,
    pub(crate) overlays: Option<&'a OverlayGrid>,
    pub(crate) ares_firestorm: &'a FirestormHouses,
    pub(crate) map_size: Option<(i32, i32)>,
    pub(crate) binary_frame: u32,
    pub(crate) module_flight_active: bool,
    pub(crate) rules: &'a RuleSet,
    pub(crate) dummy: &'a SharedCellDummy,
}

/// Deterministic Phase 4a plan for one active Bullet id.
// This array is filled in place and nearly every slot is in flight. Inline
// the result to avoid an allocation on a worker and a free on the owner
// for every projectile on every tick.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub(crate) enum BulletPlan {
    /// Projectile is waiting on its `awaited_anim` and mutates no state.
    Waiting,
    /// Pure flight step with zero trailers, detonations, expirations, nukes, or
    /// fallback Dummy stamps.
    PureFlight(Projectile),
    /// Needs serial `visit_logic_bullet` in exact `LogicVector` order.
    Deferred,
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
    // Ares `ObjectClass_Update_AlphaLight` (`10047730`) runs at the head of
    // BulletClass::AI only for bullets whose ProjectileType names an
    // `AlphaImage=`; other bullets stay in the parallel flight phase.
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
        terrain_objects: view.terrain_objects,
        interner: view.interner,
        alliances: view.alliances,
        overlays: view.overlays,
        rules: view.rules,
        map_size: view.map_size,
        ares_firestorm: view.ares_firestorm,
    };
    let nuke_ball_type = || crate::sim::superweapon::nuke::nuke_ball_type(view.rules);
    let nuke = NukeImpactContext::new(view.interner, &nuke_ball_type);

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

    if result.detonations.is_empty()
        && result.expired.is_empty()
        && !result.ares_firestormed
        && result.nuke_impacts().is_empty()
    {
        BulletPlan::PureFlight(local)
    } else {
        BulletPlan::Deferred
    }
}

/// Commit all pure Phase 4a flight updates in exact `bullet_ids` order and
/// return the deferred Bullet ids for serial `visit_logic_bullet`.
pub(crate) fn apply_pure_bullet_batch(
    projectiles: &mut ProjectileStore,
    bullet_ids: &[u64],
    plans: Vec<BulletPlan>,
) -> Vec<u64> {
    let mut deferred = Vec::new();
    for (&id, plan) in bullet_ids.iter().zip(plans) {
        match plan {
            BulletPlan::Waiting => {}
            BulletPlan::PureFlight(updated) => projectiles.commit_pure_flight(id, updated),
            BulletPlan::Deferred => deferred.push(id),
        }
    }
    deferred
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
            "[Warheads]\n0=AP\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Projectiles]\n0=Cannon\n1=Smoker\n\
             [Cannon]\nSpeed=40\n\
             [Smoker]\nSpeed=40\nImage=Smoker\n\
             [Animations]\n0=SMOKE\n\
             [Weapons]\n0=105mm\n1=SmokeGun\n\
             [105mm]\nDamage=50\nROF=60\nRange=10\nProjectile=Cannon\nWarhead=AP\nSpeed=40\n\
             [SmokeGun]\nDamage=50\nROF=60\nRange=10\nProjectile=Smoker\nWarhead=AP\nSpeed=40\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nPrimary=105mm\nSecondary=SmokeGun\n\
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
            terrain_objects: sim.terrain_objects.objects(),
            interner: &sim.interner,
            alliances: &sim.house_alliances,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            ares_firestorm: &sim.ares_firestorm,
            map_size: map_size_diamond(sim.playfield_bounds(), sim.playfield_size_height()),
            binary_frame: sim.session.binary_frame(),
            module_flight_active: false,
            rules,
            dummy,
        }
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
        let deferred = apply_pure_bullet_batch(&mut sim_par.projectiles, &[500], plans);
        assert!(deferred.is_empty());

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
    fn detonating_dummy_target_and_trailing_bullets_defer_to_serial() {
        let rules = bullet_rules();
        let mut sim = rival_arena(&rules, 0x72);
        sim.interner.cover_types(&rules);
        let wh = sim.interner.intern("AP");
        let cannon = sim.interner.intern("Cannon");
        let smoker = sim.interner.intern("Smoker");

        // 501: fuse = 0 -> detonates immediately.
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
        assert!(matches!(plans[0], BulletPlan::Deferred));
        assert!(matches!(plans[1], BulletPlan::Deferred));
        assert!(matches!(plans[2], BulletPlan::Deferred));
        let deferred = apply_pure_bullet_batch(&mut sim.projectiles, &[501, 502, 503], plans);
        assert_eq!(deferred, vec![501, 502, 503]);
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
        let deferred = apply_pure_bullet_batch(&mut sim.projectiles, &[601, 602], plans);
        assert_eq!(deferred, vec![602]);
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
}

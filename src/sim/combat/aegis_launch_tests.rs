//! Retail Aegis shots through the production FireAt owner. Launch fixtures
//! begin after admission; scalable enrollment also exercises UnitTarget's
//! actual admission. Release captures cover commands and the scheduler.
//! Native launch-vector comparisons
//! live in projectile::launch's radial_launch.json consumer.

use super::{CombatEmit, TargetKind, build_attacker_snapshot, combat_weapon, world_fire};
use crate::rules::ruleset::RuleSet;
use crate::sim::projectile::{Projectile, ProjectileVelocity};
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation};

struct AegisScene {
    world: Simulation,
    rules: RuleSet,
    aegis: u64,
    target: u64,
}

impl AegisScene {
    fn new(elite: bool) -> Option<Self> {
        let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
        let mut world = crate::sim::arena_fixture::rival_arena(&rules, 31);
        intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        // This component fixture starts with admitted actors. The all-land
        // arena is not a ship-placement test; retain its production cells for
        // FireAt's coordinates and projectile registration after construction.
        let terrain = world.map.resolved_terrain.take();
        let aegis = world
            .spawn_object("AEGIS", "Americans", 10, 20, 0, &rules)
            .expect("admitted retail Aegis");
        world.map.resolved_terrain = terrain;
        let target = world
            .spawn_object("ZEP", "Russians", 15, 20, 0, &rules)
            .expect("retail airborne target");
        world
            .substrate
            .entities
            .get_mut(target)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(700));
        if elite {
            world
                .substrate
                .entities
                .get_mut(aegis)
                .unwrap()
                .veterancy
                .set_elite();
        }
        assert!(
            world
                .assign_target_represented(
                    aegis,
                    Some(TargetKind::Entity(target)),
                    &rules,
                    &mut FrameEffects::default(),
                )
                .is_ok()
        );
        // These launch/burst controls retain an explicit Attack target. Guard
        // DistributedFire's history/null setter is exercised by the joined
        // world::aegis_distributed_fire_tests production frame fixture.
        world
            .substrate
            .mission_assign_exact(
                aegis,
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Attack,
                ),
                world.session.binary_frame(),
            )
            .unwrap();
        Some(Self {
            world,
            rules,
            aegis,
            target,
        })
    }

    fn radial_index(&self) -> i32 {
        self.world
            .substrate
            .entities
            .get(self.aegis)
            .unwrap()
            .seldom
            .weapon_burst
            .radial_index()
    }

    fn burst_index(&self) -> i32 {
        self.world
            .substrate
            .entities
            .get(self.aegis)
            .unwrap()
            .seldom
            .weapon_burst
            .index()
    }

    fn fire(&mut self, frame: u32) -> Projectile {
        self.world.session.set_binary_frame_for_test(frame);
        let actor = self.world.substrate.entities.get(self.aegis).unwrap();
        let object = self.rules.object("AEGIS").unwrap();
        let selected = combat_weapon::resolve_weapon_index(
            &self.rules,
            actor,
            object,
            0,
            &self.world.substrate.entities,
            &self.world.interner,
        )
        .expect("retail normal/elite primary");
        let expected_weapon =
            if actor.veterancy.rank_kind() == super::veterancy::VeterancyRank::Elite {
                "MedusaE"
            } else {
                "Medusa"
            };
        assert_eq!(selected.weapon.id, expected_weapon);
        let target = self.world.substrate.entities.get(self.target).unwrap();
        let shot = world_fire::AdmittedFire {
            prepared: None,
            attacker_override: None,
            snap: build_attacker_snapshot(
                actor,
                self.world
                    .substrate
                    .entities
                    .body_facing(actor.stable_id())
                    .unwrap(),
                self.world
                    .substrate
                    .entities
                    .mission(actor.stable_id())
                    .unwrap(),
                TargetKind::Entity(self.target),
                None,
            ),
            obj: object,
            selected,
            target_coords: (
                target.position.rx(),
                target.position.ry(),
                target.position.sub_x(),
                target.position.sub_y(),
            ),
            target_type_ref: target.type_ref(),
            is_garrison: false,
            force_full_rearm: false,
        };
        let mut emitted = CombatEmit::default();
        let id = world_fire::emit_admitted_fire(
            &mut self.world,
            &self.rules,
            shot,
            frame,
            &mut emitted,
            None,
            &mut FrameEffects::default(),
            true,
        )
        .expect("admitted retail Medusa creates a Bullet");
        assert_eq!(emitted.fire_events.len(), 1);
        let bullet = self.world.projectiles.get(id).unwrap();
        assert_eq!(
            self.world
                .interner
                .resolve(bullet.payload().installed_weapon().unwrap()),
            expected_weapon
        );
        assert_eq!(bullet.source_id(), self.aegis);
        assert_eq!(
            bullet.target(),
            crate::sim::projectile::ProjectileTarget::Entity(self.target)
        );
        assert_eq!(bullet.guidance().unwrap().rot, 20);
        assert_eq!(bullet.guidance().unwrap().course_lock_duration, 15);
        bullet.clone()
    }
}

/// Techno6FEADA..6FEBDC consumes +43C per actual FireAt call, independently
/// of CurrentBurstIndex. The elite retail Burst=2 still visits two successive
/// fan directions, rather than incrementing once per volley.
#[test]
fn retail_normal_and_elite_medusa_advance_the_fan_per_actual_shot() {
    for elite in [false, true] {
        let Some(mut scene) = AegisScene::new(elite) else {
            return;
        };
        assert_eq!(
            scene.rules.object("AEGIS").unwrap().radial_fire_segments,
            10
        );
        let mut velocities: Vec<ProjectileVelocity> = Vec::new();
        for shot in 0..12 {
            assert_eq!(scene.radial_index(), shot % 10);
            assert_eq!(scene.burst_index(), if elite { shot % 2 } else { 0 });
            let bullet = scene.fire(100 + shot as u32 * 40);
            velocities.push(bullet.velocity());
            assert_eq!(scene.radial_index(), (shot + 1) % 10);
            assert_eq!(scene.burst_index(), if elite { (shot + 1) % 2 } else { 0 });
        }
        assert_eq!(
            velocities[0], velocities[10],
            "same fan position after ten shots"
        );
        assert_eq!(velocities[1], velocities[11], "second position repeats too");
        for (index, velocity) in velocities[..10].iter().enumerate() {
            assert!(
                !velocities[..index].contains(velocity),
                "distinct fan position {index}"
            );
        }
    }
}

/// Assign_Target6FCF5B resets only the ordinary burst word on a changed null
/// target. +43C survives both replacement and clearing the target.
#[test]
fn target_replacement_and_null_preserve_the_next_radial_shot() {
    let Some(mut scene) = AegisScene::new(true) else {
        return;
    };
    scene.fire(100);
    assert_eq!((scene.radial_index(), scene.burst_index()), (1, 1));
    let other = scene
        .world
        .spawn_object("ZEP", "Russians", 15, 21, 0, &scene.rules)
        .unwrap();
    assert!(
        scene
            .world
            .assign_target_represented(
                scene.aegis,
                Some(TargetKind::Entity(other)),
                &scene.rules,
                &mut FrameEffects::default(),
            )
            .is_ok()
    );
    assert_eq!((scene.radial_index(), scene.burst_index()), (1, 1));
    assert!(
        scene
            .world
            .assign_target_represented(
                scene.aegis,
                None,
                &scene.rules,
                &mut FrameEffects::default(),
            )
            .is_ok()
    );
    // Ares TechnoClass_SetTarget_Burst (1005D320, hook 0x6FCF53) keeps the
    // burst word through the NULL target, so the next shot ends the burst
    // (`mission::concrete_effects::represented_assign_target_admitted`).
    let ares = scene.rules.ares_form();
    assert_eq!(
        (scene.radial_index(), scene.burst_index()),
        (1, i32::from(ares))
    );
    assert!(
        scene
            .world
            .assign_target_represented(
                scene.aegis,
                Some(TargetKind::Entity(scene.target)),
                &scene.rules,
                &mut FrameEffects::default(),
            )
            .is_ok()
    );
    scene.fire(140);
    assert_eq!(
        (scene.radial_index(), scene.burst_index()),
        (2, i32::from(!ares))
    );
}

/// Unit's native Size746DD0 includes +43C and Load70BF50 does not reset it.
/// The two histories below continue from the same save with real emitted
/// bullets; the deliberately canonical RNG accounts for retail's load reset.
#[test]
fn mid_fan_snapshot_retains_counter_hash_and_continued_shots() {
    let Some(mut scene) = AegisScene::new(true) else {
        return;
    };
    for shot in 0..5 {
        scene.fire(100 + shot * 40);
    }
    assert_eq!((scene.radial_index(), scene.burst_index()), (5, 1));
    scene.world.scenario_rng = crate::sim::rng::SimRng::new(0);
    let terrain = scene.world.map.resolved_terrain.as_ref().unwrap().clone();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&scene.world, 0, 0, "aegis", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    loaded.restore_after_snapshot_load().unwrap();
    loaded.resolve_type_handles(&scene.rules);
    loaded.install_resolved_terrain_for_new_map(terrain);
    assert!(loaded.rebuild_dynamic_navigation(&scene.rules));
    let mut restored = AegisScene {
        world: loaded,
        rules: crate::rules::retail_ini_fixture::retail_battle_rules()
            .expect("same retail rule sources")
            .rules,
        aegis: scene.aegis,
        target: scene.target,
    };
    assert_eq!((restored.radial_index(), restored.burst_index()), (5, 1));
    // BulletLoad46AE9C..46AEB0 restarts both timers at the loaded frame;
    // C4/CC is represented by arm_timer. Compare against that native load
    // result, then apply the same documented reset to the reference history.
    let loaded_frame = scene.world.session.binary_frame() as i32;
    assert_eq!(
        scene.world.projectiles.len(),
        restored.world.projectiles.len()
    );
    for (id, after) in restored.world.projectiles.iter() {
        let before = scene.world.projectiles.get_mut(*id).unwrap();
        assert_eq!(after.arm_timer().start_frame(), loaded_frame);
        assert_eq!(after.arm_timer().duration(), 0);
        before.arm_timer_mut_for_test().start(loaded_frame, 0);
        assert_eq!(
            before, after,
            "BulletLoad changes only the represented timer for bullet {id}"
        );
    }
    // LoadContent67E739 clears the old scalable vector; BulletLoad46AE70
    // does not reenroll. Raw BulletType+2E8 survives its46C6A0 load.
    assert!(restored.world.projectiles.scalable_members().is_empty());
    let kind = scene.world.interner.get("MedusaProjectile").unwrap();
    assert_eq!(
        scene.world.projectiles.scaled_spawn_delay(kind),
        restored.world.projectiles.scaled_spawn_delay(kind)
    );
    scene.world.projectiles.restore_scalable_after_load();
    assert_eq!(scene.world.state_hash(), restored.world.state_hash());
    let hash = restored.world.state_hash();
    let saved_burst = restored
        .world
        .substrate
        .entities
        .get(restored.aegis)
        .unwrap()
        .seldom
        .weapon_burst;
    restored
        .world
        .substrate
        .entities
        .get_mut(restored.aegis)
        .unwrap()
        .seldom
        .weapon_burst
        .take_radial_index(10);
    assert_ne!(
        hash,
        restored.world.state_hash(),
        "independent radial state participates in hash"
    );
    restored
        .world
        .substrate
        .entities
        .get_mut(restored.aegis)
        .unwrap()
        .seldom
        .weapon_burst = saved_burst;
    assert_eq!(hash, restored.world.state_hash());
    for shot in 5..12 {
        let expected = scene.fire(100 + shot * 40);
        let actual = restored.fire(100 + shot * 40);
        assert_eq!(actual, expected, "continued shot {shot}");
        assert_eq!(restored.world.state_hash(), scene.world.state_hash());
    }
}

/// Scalable's global bookkeeping affects the Trailer cadence (46C840).
/// Bullet AI466826 tests Trailer before reading the scaled delay466834;
/// the selected stock scalable types cannot observe it without a Trailer.
#[test]
fn retail_scalable_projectiles_have_no_trailer_and_medusa_keeps_its_line_trail() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let scalable: Vec<_> = fixture
        .rules
        .projectiles_iter()
        .filter(|kind| kind.scalable)
        .collect();
    assert!(
        !scalable.is_empty(),
        "retail scalable family must be present"
    );
    for kind in scalable {
        assert!(
            kind.trailer.is_none(),
            "{} observes scaled Trailer cadence",
            kind.id
        );
    }
    let medusa = fixture.rules.projectile("MedusaProjectile").unwrap();
    assert!(medusa.scalable);
    assert!(medusa.use_line_trail);
    assert!(medusa.trailer.is_none());
    assert_eq!(medusa.rot, 20);
    assert_eq!(medusa.course_lock_duration, 15);
    assert_eq!(medusa.arm, 1);
    assert_eq!(fixture.rules.weapon("Medusa").unwrap().burst, 1);
    assert_eq!(fixture.rules.weapon("MedusaE").unwrap().burst, 2);
}

/// The actual Unit FireAt wrapper enrolls both normal and elite Medusa
/// returns, despite their null Trailer. Elite Burst2 still counts each shot.
#[test]
fn retail_normal_and_elite_aegis_unit_fire_enrolls_each_returned_bullet() {
    for elite in [false, true] {
        let Some(mut scene) = AegisScene::new(elite) else {
            return;
        };
        assert!(
            scene
                .rules
                .weapon(if elite { "MedusaE" } else { "Medusa" })
                .unwrap()
                .omni_fire
        );
        let owner = scene
            .world
            .substrate
            .entities
            .get(scene.aegis)
            .unwrap()
            .owner();
        let victim = &scene
            .world
            .substrate
            .entities
            .get(scene.target)
            .unwrap()
            .position;
        scene
            .world
            .fog
            .mark_visible_for_owner(owner, victim.rx(), victim.ry());
        for index in 0..8 {
            let before = scene.world.projectiles.len();
            let visit = if index == 0 {
                world_fire::FireVisit::UnitTarget(scene.aegis)
            } else {
                world_fire::FireVisit::Direct {
                    id: scene.aegis,
                    target: TargetKind::Entity(scene.target),
                    weapon_index: 0,
                }
            };
            scene
                .world
                .commit_fire_visit(visit, &scene.rules, None, &mut FrameEffects::default());
            assert_eq!(scene.world.projectiles.len(), before + 1);
        }
        let ids: Vec<_> = scene.world.projectiles.iter().map(|(&id, _)| id).collect();
        assert_eq!(scene.world.projectiles.scalable_members(), ids);
        let type_id = scene.world.interner.get("MedusaProjectile").unwrap();
        let kind = scene.rules.projectile("MedusaProjectile").unwrap();
        assert!(kind.scalable);
        assert_eq!(kind.trailer, None);
        assert_eq!(scene.world.projectiles.scaled_spawn_delay(type_id), 3);
        // No Trailer means no cadence IDIV or Anim allocation at the header;
        // the separate retained line trail remains the existing visual owner.
        let bullet = ids[0];
        let head = scene.world.projectiles.begin_ai_visit(bullet).unwrap();
        assert!(scene.world.projectiles.trailer(&head, kind, 3).is_none());
    }
}

/// VERA (`[General] AlternateSingleBurstUnitSides=`, else Fix Original
/// Gameplay Bugs) and NPatch (#2949): a `Burst=1` Unit with a non-zero lateral
/// FLH alternates burst parity and launch sides under the switch or the key,
/// keeps single-side launches natively and with
/// `AlternateSingleBurstUnitSides=no` even under the switch, and leaves
/// zero-lateral units (`MTNK`-style single barrels) at `index == 0` unless
/// `NPatch=yes` is on.
#[test]
fn alternate_single_burst_unit_sides_mirrors_lateral_flh_and_preserves_zero_lateral() {
    use crate::rules::ini_parser::IniFile;

    let rules_ini = IniFile::from_str(
        "[VehicleTypes]\n0=DUAL\n1=SINGLE\n\
         [DUAL]\nStrength=200\nSpeed=6\nPrimary=Gun\n\
         [SINGLE]\nStrength=200\nSpeed=6\nPrimary=Gun\n\
         [Gun]\nDamage=10\nROF=10\nRange=8\nBurst=1\nProjectile=Proj\nWarhead=WH\n\
         [Proj]\nInviso=no\nSpeed=40\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let art_ini = IniFile::from_str(
        "[DUAL]\nPrimaryFireFLH=15,10,50\n\
         [SINGLE]\nPrimaryFireFLH=150,0,100\n",
    );

    let fire_three = |unit_type: &str, alternate_switch: Option<bool>, npatch: bool, fix: bool| {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .expect("synthetic dual/single rules");
        rules.general.alternate_single_burst_unit_sides = alternate_switch;
        rules.general.fix_original_bugs = fix;
        rules.set_npatch_fixes_for_test(npatch);
        let mut world = crate::sim::arena_fixture::rival_arena(&rules, 31);
        intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        let shooter = world
            .spawn_object(unit_type, "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let target = world
            .spawn_object("SINGLE", "Russians", 14, 10, 0, &rules)
            .expect("spawn target");
        world
            .assign_target_represented(
                shooter,
                Some(TargetKind::Entity(target)),
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        world
            .substrate
            .mission_assign_exact(
                shooter,
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Attack,
                ),
                0,
            )
            .unwrap();
        let mut indices = Vec::new();
        let mut positions = Vec::new();
        for shot_num in 0..3u32 {
            let frame = 100 + shot_num * 20;
            world.session.set_binary_frame_for_test(frame);
            let actor = world.substrate.entities.get(shooter).unwrap();
            let obj = rules.object(unit_type).unwrap();
            let selected = combat_weapon::resolve_weapon_index(
                &rules,
                actor,
                obj,
                0,
                &world.substrate.entities,
                &world.interner,
            )
            .expect("primary weapon");
            let target_entity = world.substrate.entities.get(target).unwrap();
            let shot = world_fire::AdmittedFire {
                prepared: None,
                attacker_override: None,
                snap: build_attacker_snapshot(
                    actor,
                    world.substrate.entities.body_facing(shooter).unwrap(),
                    world.substrate.entities.mission(shooter).unwrap(),
                    TargetKind::Entity(target),
                    None,
                ),
                obj,
                selected,
                target_coords: (
                    target_entity.position.rx(),
                    target_entity.position.ry(),
                    target_entity.position.sub_x(),
                    target_entity.position.sub_y(),
                ),
                target_type_ref: target_entity.type_ref(),
                is_garrison: false,
                force_full_rearm: false,
            };
            let mut emitted = CombatEmit::default();
            let id = world_fire::emit_admitted_fire(
                &mut world,
                &rules,
                shot,
                frame,
                &mut emitted,
                None,
                &mut FrameEffects::default(),
                true,
            )
            .expect("non-inviso projectile created");
            positions.push(world.projectiles.get(id).unwrap().position());
            indices.push(
                world
                    .substrate
                    .entities
                    .get(shooter)
                    .unwrap()
                    .seldom
                    .weapon_burst
                    .index(),
            );
        }
        (indices, positions)
    };

    let (dual_default_idx, dual_default_pos) = fire_three("DUAL", None, false, true);
    assert_eq!(dual_default_idx, vec![1, 0, 1]);
    assert_ne!(
        dual_default_pos[0], dual_default_pos[1],
        "Fix Original Gameplay Bugs mirrors consecutive shots on lateral FLH"
    );
    assert_eq!(
        dual_default_pos[0], dual_default_pos[2],
        "alternates back to the original side every two shots"
    );

    assert_eq!(
        fire_three("DUAL", Some(true), false, false).0,
        vec![1, 0, 1]
    );
    for (key, fix) in [(None, false), (Some(false), false), (Some(false), true)] {
        let (dual_stock_idx, dual_stock_pos) = fire_three("DUAL", key, false, fix);
        assert_eq!(dual_stock_idx, vec![0, 0, 0], "{key:?} {fix}");
        assert_eq!(
            dual_stock_pos[0], dual_stock_pos[1],
            "native, or AlternateSingleBurstUnitSides=no, keeps stock single-side launch"
        );
    }

    let (single_default_idx, _) = fire_three("SINGLE", None, false, true);
    assert_eq!(
        single_default_idx,
        vec![0, 0, 0],
        "zero-lateral unit keeps native burst_index == 0 under the switch"
    );

    let (single_npatch_idx, _) = fire_three("SINGLE", Some(false), true, false);
    assert_eq!(
        single_npatch_idx,
        vec![1, 0, 1],
        "NPatch=yes still alternates every Burst=1 unit regardless of lateral FLH"
    );
}

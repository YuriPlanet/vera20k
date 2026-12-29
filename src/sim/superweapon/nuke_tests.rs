//! The nuclear missile: Launch case 0 and the `NUKE` warhead's impact
//! against `tools/superweapon_oracle.json` (`nuke_launch`, `nuke_impact`,
//! `nuke_wait`, `nuke_flash`, `nuke_lighting_read`; `--check` regenerates
//! them), and the missile through production frames on retail rules: the
//! launch command, the silo's flight, NukeMaker's falling warhead, its
//! impact's flash and `NUKEBALL`, and its strike.

use super::chronosphere_tests::{retail_rules_binding, world_with};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimId;
use crate::sim::anim_class::destroy_anim;
use crate::sim::anim_class::scalar_delete_anim;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::{
    NukeImpactContext, ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload,
    ProjectileSpawn, ProjectileTarget, ProjectileTrajectory, ProjectileVelocity,
    ProjectileVisualState, TargetExpiryPolicy,
};
use crate::sim::scenario_session::ScenarioLightingState;
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::util::save_codec;
use serde_json::{Value, json};

/// The lib fixture's supplied `NUKEBALL.SHP` frame bound; no SHP is loaded.
const NUKE_BALL_FRAMES: i32 = 20;

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn ints(value: &Value) -> Vec<i32> {
    value.as_array().unwrap().iter().map(int).collect()
}

fn has_event(row: &Value, name: &str) -> bool {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|event| event[0] == name)
}

/// A straight bullet at `origin` carrying `warhead`, aimed ten cells east.
fn nuke_spawn(
    interner: &mut StringInterner,
    warhead: &str,
    origin: ProjectileCoord,
    weapon: Option<&crate::rules::weapon_type::WeaponType>,
) -> ProjectileSpawn {
    let target = ProjectileCoord::new(origin.x + 10 * 256, origin.y, origin.z);
    ProjectileSpawn {
        native_unique_id: 0,
        line_trail: None,
        flat: false,
        source_id: 0,
        origin,
        target: ProjectileTarget::Cell {
            rx: (target.x / 256) as u16,
            ry: (target.y / 256) as u16,
        },
        initial_target_position: target,
        payload: ProjectilePayload::new(
            600,
            interner.intern(warhead),
            weapon
                .and_then(|weapon| weapon.projectile.as_deref())
                .map(|name| interner.intern(name)),
            weapon.is_some_and(|weapon| weapon.bright),
        )
        .with_installed_weapon(weapon.map(|weapon| interner.intern(&weapon.id))),
        speed_leptons_per_frame: 64,
        velocity: ProjectileVelocity::new(64, 0, 0),
        trajectory: ProjectileTrajectory::Straight,
        guidance: None,
        visual: ProjectileVisualState::new(0, 0, 0),
        arm_frames: 0,
        fuse_frames: None,
        ranged_fuse: false,
        tracks_target: false,
        target_expiry: TargetExpiryPolicy::Expire,
        collision: ProjectileCollisionPolicy::NONE,
    }
}

/// The flash's status and timer as native stores them.
fn flash_state(lighting: &ScenarioLightingState) -> Vec<i32> {
    let (status, start, duration) = lighting.nuke_flash_for_test();
    vec![status, start, duration]
}

/// ScreenNukeFlash and the head of `LightningStorm::Process` once a frame
/// against the native rows: the flash's status and timer, the fade timer,
/// the target and tint the start selects (RecalcLighting's RGB) and the
/// relight when the fade-in ends; then single steps at each test's edges,
/// a timer whose sum wraps included. Status 3 has no writer but the save
/// stream (`0x0053993E`), so its row is not compared; the fade-out function
/// at `0x0053AC50` has no caller.
#[test]
fn flash_matches_native() {
    let oracle = oracle();
    let flash = &oracle["nuke_flash"];
    let runs = flash["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    for run in runs {
        let frame = int(&run["frame"]);
        let mut lighting = ScenarioLightingState::default();
        let timer = ints(&run["timer"]);
        lighting.set_transition_timer_for_test(CdTimer::from_raw(timer[0], timer[1]));
        lighting.set_target_ambient_for_test(int(&run["target_before"]));

        lighting.start_nuke_flash(frame);

        let start = &run["start"];
        assert_eq!(flash_state(&lighting), ints(&start["flash"]));
        let timer = lighting.transition_timer();
        assert_eq!(
            vec![timer.start_frame(), timer.duration()],
            ints(&start["timer"])
        );
        assert_eq!(lighting.target_ambient(), int(&start["target"]));
        let recalc = &start["events"][0];
        assert_eq!(recalc[0], "recalc");
        assert_eq!(int(&recalc[4]), 1);
        let rgb = [int(&recalc[1]), int(&recalc[2]), int(&recalc[3])];
        assert_eq!(lighting.alternate_rgb(), Some(rgb));
        let mut steps = Vec::new();
        let mut last = flash_state(&lighting);
        for offset in 1..=int(&run["frames"]) {
            let relit = lighting.step_nuke_flash(frame + offset);
            let now = flash_state(&lighting);
            if now != last || relit {
                steps.push(json!([offset, now[0], now[1], now[2], relit]));
            }
            last = now;
        }
        let native: Vec<Value> = run["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| {
                let relit = step[4]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|event| event[0] == "update_lighting");
                json!([step[0], step[1], step[2], step[3], relit])
            })
            .collect();
        assert_eq!(steps, native);
    }
    let steps = flash["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 11);
    for row in steps {
        let status = int(&row["status"]);
        if status == 3 {
            continue;
        }
        let mut lighting = ScenarioLightingState::default();
        lighting.set_nuke_flash_for_test(status, int(&row["start"]), int(&row["duration"]));
        let relit = lighting.step_nuke_flash(int(&row["frame"]));
        assert_eq!(flash_state(&lighting), ints(&row["after"]), "{row}");
        assert_eq!(relit, has_event(row, "update_lighting"), "{row}");
    }
}

/// Installed Ares's Process head (`10037330`, hook `0x53A6CF`) steps only a
/// nonnegative flash duration: one below -1, which only Ares stores, never
/// fades out there (stock's `!= -1` test would fade it at once).
#[test]
fn ares_flash_with_a_negative_duration_never_steps() {
    let mut lighting = ScenarioLightingState::default();
    lighting.set_nuke_flash_for_test(1, 100, -5);
    assert!(!lighting.step_nuke_flash(5000));
    assert_eq!(flash_state(&lighting), [1, 100, -5]);
}

fn step(sim: &mut Simulation, rules: &RuleSet) {
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), None, None, 33);
}

/// Steps until `done` holds, at most `frames` times; the frames it took.
fn run_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    frames: u32,
    mut done: impl FnMut(&Simulation) -> bool,
) -> u32 {
    for frame in 1..=frames {
        step(sim, rules);
        if done(sim) {
            return frame;
        }
    }
    panic!("not reached in {frames} frames");
}

/// A real impact owns the first waiter and constructs its NUKEBALL through
/// the production creator. The image bound remains a lib fixture input.
fn impact_waiting_nuke(sim: &mut Simulation, rules: &RuleSet) -> (u64, AnimId) {
    let at = ProjectileCoord::new(8 * 256 + 128, 8 * 256 + 128, 0);
    let id = sim.substrate.allocate_stable_id();
    let mut spawn = nuke_spawn(&mut sim.interner, "NUKE", at, rules.weapon("NukePayload"));
    // The shared head fixture aims ten cells east. This local impact must
    // instead retain its own target/reference: the real post-wait ladder
    //468D80(impactFlag0) reads that reference before handing off damage.
    spawn.target = ProjectileTarget::Cell { rx: 8, ry: 8 };
    spawn.initial_target_position = at;
    sim.admit_projectile(id, spawn);
    // Fire's placement owner (BulletType46C4F0) may raise the original
    // coordinate above the floor. Preserve its admitted Location; FireCoord
    // and the proximity reference remain the supplied ground coordinate.
    let admitted = sim.projectiles.get(id).unwrap().position();
    assert_eq!((admitted.x, admitted.y), (at.x, at.y));
    assert_eq!(sim.projectiles.get(id).unwrap().launch_origin(), at);
    let context = NukeImpactContext::new(&sim.interner, &|| true);
    let impact = sim
        .projectiles
        .get_mut(id)
        .unwrap()
        .nuke_impact(
            &context,
            sim.map.resolved_terrain.as_ref(),
            &SharedCellDummy::fresh(),
            admitted,
        )
        .unwrap();
    super::nuke::impact(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.projectiles,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.lightning_storm,
        &sim.psychic_dominator,
        &mut sim.alpha_shapes,
        rules,
        impact,
    );
    let bullet = sim.projectiles.get(id).unwrap();
    assert_eq!(bullet.target(), ProjectileTarget::Cell { rx: 8, ry: 8 });
    assert_eq!(
        bullet.proximity_reference(),
        at,
        "the continuation's strike input"
    );
    assert_eq!(
        bullet.position(),
        admitted,
        "the impact retains its admitted Location"
    );
    assert!(bullet.awaiting_anim());
    let ball = bullet
        .awaited_anim()
        .expect("the real impact constructed NUKEBALL");
    assert_eq!(
        sim.interner.resolve(sim.anim(ball).unwrap().type_id()),
        "NUKEBALL"
    );
    (id, ball)
}

#[test]
fn nuke_awaited_anim_expiry_after_waiter_retirement_is_safe() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let (rules, mut sim, _) = world_with(rules, 64, &[]);
    let (id, ball) = impact_waiting_nuke(&mut sim, &rules);
    // Warm the shared index, then retire the actual admitted waiter first.
    sim.spawn_named_anim(
        &rules,
        "NUKEBALL",
        crate::sim::anim_class::AnimWorldCoord {
            x: 20 * 256,
            y: 20 * 256,
            z: 0,
        },
        1,
        0x600,
        0,
    );
    let unrelated = sim
        .anims()
        .find(|(other, anim)| **other != ball && sim.interner.resolve(anim.type_id()) == "NUKEBALL")
        .map(|(&id, _)| id)
        .unwrap();
    sim.notify_anim_pointer_expired(unrelated);
    assert_eq!(sim.projectiles.get(id).unwrap().awaited_anim(), Some(ball));
    scalar_delete_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.expiry_listeners,
        &mut sim.alpha_shapes,
        unrelated,
    );
    assert!(sim.retire_non_entity_object(id, crate::sim::world::UninitContext::new(&rules)));
    sim.process_pending_delete();
    assert!(sim.projectiles.get(id).is_none());
    assert!(sim.anim(ball).is_some());
    destroy_anim(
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
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        ball,
        &rules,
    );
    sim.process_pending_delete();
    assert!(sim.anim(ball).is_none());
    assert!(sim.projectiles.is_empty());
}

#[test]
fn nuke_awaited_anim_reference_restore_validates_without_wait_flag() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let (rules, mut sim, _) = world_with(rules, 64, &[]);
    // A non-waiting Bullet holding +154 remains a strong native load reference.
    let id = sim.substrate.allocate_stable_id();
    let at = ProjectileCoord::new(8 * 256 + 128, 8 * 256 + 128, 0);
    let spawn = nuke_spawn(&mut sim.interner, "NUKE", at, rules.weapon("NukePayload"));
    sim.admit_projectile(id, spawn);
    assert!(!sim.projectiles.get(id).unwrap().awaiting_anim());
    sim.projectiles.await_anim(id, Some(9999));
    let before = save_codec::serialize(&sim.projectiles).unwrap();
    assert_eq!(
        sim.restore_after_snapshot_load(),
        Err(
            crate::sim::snapshot::SnapshotRestoreError::UnresolvedObjectReference {
                source_registry: "ProjectileStore",
                source_id: id,
                field: "awaited_anim",
                target_registry: "AnimStore",
                target_id: 9999,
            }
        )
    );
    assert_eq!(
        save_codec::serialize(&sim.projectiles).unwrap(),
        before,
        "invalid restore leaves Bullet state atomic"
    );
    let (_, ball) = impact_waiting_nuke(&mut sim, &rules);
    sim.projectiles.await_anim(id, Some(ball));
    sim.restore_after_snapshot_load().unwrap();
    assert!(!sim.projectiles.get(id).unwrap().awaiting_anim());
    assert_eq!(sim.projectiles.get(id).unwrap().awaited_anim(), Some(ball));
    destroy_anim(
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
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        ball,
        &rules,
    );
    assert_eq!(
        sim.projectiles.get(id).unwrap().awaited_anim(),
        None,
        "a restored non-waiting holder is indexed independently of the wait flag"
    );
}

#[test]
fn nuke_pending_anim_snapshot_retains_the_notified_null_waiter() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let (id, ball) = impact_waiting_nuke(&mut sim, &rules);
    destroy_anim(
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
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        ball,
        &rules,
    );
    assert!(sim.anim(ball).is_some());
    assert!(sim.substrate.pending_delete.contains_object(&ball));
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&sim, 1, 2, "pending nuke anim", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    assert!(restored.anim(ball).is_some());
    assert!(restored.substrate.pending_delete.contains_object(&ball));
    let bullet = restored.projectiles.get(id).unwrap();
    assert!(bullet.awaiting_anim());
    assert_eq!(bullet.awaited_anim(), None);
    step(&mut restored, &rules);
    assert!(restored.projectiles.get(id).is_none());
    assert!(restored.anim(ball).is_none());
    assert!(restored.radiation.site_at((8, 8)).is_some());
}

#[test]
fn nuke_natural_retirement_boundary_snapshot_continues_once() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let (id, ball) = impact_waiting_nuke(&mut sim, &rules);
    run_until(&mut sim, &rules, 100, |sim| sim.anim(ball).is_none());
    let bullet = sim.projectiles.get(id).unwrap();
    assert!(bullet.awaiting_anim());
    assert_eq!(bullet.awaited_anim(), None);
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&sim, 1, 2, "nuke retirement", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    // Same native load normalization as the live-wait save test below.
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let frame = sim.session.binary_frame() as i32;
    sim.projectiles.restart_arm_timers_after_load(frame);
    assert_eq!(restored.state_hash(), sim.state_hash());
    for _ in 0..3 {
        step(&mut sim, &rules);
        step(&mut restored, &rules);
        assert_eq!(restored.state_hash(), sim.state_hash());
        assert!(
            sim.projectiles.get(id).is_none(),
            "the first resumed visit strikes once"
        );
    }
    assert!(sim.radiation.site_at((8, 8)).is_some());
}

/// A save in the middle of the wait and the flash restores both: the
/// restored world hashes as the original does and then steps alike through
/// the detonation and the flash's end.
#[test]
fn retail_nuke_wait_and_flash_survive_save_and_load() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let at = ProjectileCoord::new(8 * 256 + 128, 8 * 256 + 128, 0);
    let id = sim.substrate.allocate_stable_id();
    let spawn = nuke_spawn(&mut sim.interner, "NUKE", at, rules.weapon("NukePayload"));
    sim.admit_projectile(id, spawn);
    // The impact as `BulletClass::AI` takes it, then five frames of the wait.
    let context = NukeImpactContext::new(&sim.interner, &|| true);
    let impact = sim
        .projectiles
        .get_mut(id)
        .unwrap()
        .nuke_impact(&context, None, &SharedCellDummy::fresh(), at)
        .unwrap();
    super::nuke::impact(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.projectiles,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.lightning_storm,
        &sim.psychic_dominator,
        &mut sim.alpha_shapes,
        &rules,
        impact,
    );
    for _ in 0..5 {
        step(&mut sim, &rules);
    }
    assert!(sim.projectiles.get(id).unwrap().awaiting_anim());
    assert!(sim.session.lighting().nuke_flash_fading_in());

    let bytes = crate::sim::snapshot::GameSnapshot::save_validated(&sim, 1, 2, "nuke wait", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    // A save carries no map: the load re-installs the scenario's cells.
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    // Align the control run to the load contract: retail's save reader
    // reinitializes the Scenario RNG, and Bullet Load restarts each bullet's
    // arm timer at the load frame (`0x0046AE9C..0x0046AEB0`).
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let frame = sim.session.binary_frame() as i32;
    sim.projectiles.restart_arm_timers_after_load(frame);
    let wait = |sim: &Simulation| {
        let bullet = sim.projectiles.get(id).unwrap();
        (
            bullet.awaiting_anim(),
            bullet.awaited_anim(),
            bullet.position(),
        )
    };
    assert_eq!(wait(&restored), wait(&sim));
    assert_eq!(restored.session.lighting(), sim.session.lighting());
    assert_eq!(restored.state_hash(), sim.state_hash());
    for frame in 1..=60 {
        step(&mut sim, &rules);
        step(&mut restored, &rules);
        assert_eq!(restored.state_hash(), sim.state_hash(), "frame {frame}");
    }
    assert!(sim.projectiles.get(id).is_none(), "detonated");
    assert_eq!(sim.session.lighting().nuke_flash_for_test().0, 0);
}

/// Mission_Missile (`0x0044CC62..0x0044CC9D`) constructs `[General]
/// NukeTakeOff=` at the launch point as the missile leaves; retail's `NUKETO`
/// carries the launch sound. The art is bound as a match loads it.
#[test]
fn a_launched_nuke_leaves_its_take_off_anim_and_sound_at_the_silo() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::SimSoundEvent;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nNukeTakeOff=LIFTOFF\n\
         [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n0=SILO\n\
         [SuperWeaponTypes]\n0=NukeSpecial\n\
         [NukeSpecial]\nType=MultiMissile\nWeaponType=NukeCarrier\nIsPowered=no\n\
         [SILO]\nStrength=1000\nNukeSilo=yes\nSuperWeapon=NukeSpecial\n\
         [NukeCarrier]\nProjectile=GiantNukeUp\nSpeed=100\nWarhead=NukeMaker\n\
         [GiantNukeUp]\nArm=2\nAcceleration=1\nVertical=yes\nDetonationAltitude=20000\n\
         [Warheads]\n0=NukeMaker\n[NukeMaker]\nNukeMaker=yes\n\
         [Animations]\n0=FIRST\n1=ELECTRO\n2=LIFTOFF\n",
    );
    let art = IniFile::from_str("[SILO]\nFoundation=1x1\n[LIFTOFF]\nStartSound=LiftoffSound\n");
    let mut rules =
        RuleSet::from_ini_with_fixed_art_and_sounds_for_test(&ini, &art, &["LiftoffSound"])
            .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    // Six empty frames: the binder reads the header's frame count.
    let mut shp = vec![0_u8; 8 + 6 * 24];
    shp[6] = 6;
    let folder = crate::test_fixture::TestDirectory::new("nuke-take-off");
    folder.write("LIFTOFF.SHP", &shp);
    let assets =
        crate::assets::asset_manager::AssetManager::from_loose_root_for_test(folder.path());
    let roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");

    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    sim.spawn_object_at_height("SILO", "Americans", 36, 36, 0, 0, &rules)
        .unwrap();
    let nuke = super::chronosphere::charge_super_for_test(&mut sim, owner, "NukeSpecial");
    assert!(sim.fire_super_weapon(
        &rules,
        owner,
        nuke,
        (46, 46),
        None,
        &mut crate::sim::world::FrameEffects::default(),
        false,
    ));
    let mut take_off = None;
    for _ in 0..40 {
        step(&mut sim, &rules);
        if let Some((_, anim)) = sim
            .anims()
            .find(|(_, anim)| sim.interner.resolve(anim.type_id()) == "LIFTOFF")
        {
            take_off.get_or_insert((anim.world_coord(), anim.z_adjust()));
        }
    }
    let (at, z_adjust) = take_off.expect("the take-off anim stands at the silo");
    let (_, missile) = sim.projectiles.iter().next().expect("the missile climbs");
    let origin = missile.launch_origin();
    assert_eq!((at.x, at.y, at.z), (origin.x, origin.y, origin.z));
    assert_eq!(z_adjust, -100);
    // The events collect until a client drains them.
    let sounds = sim
        .sound_events
        .iter()
        .filter(|event| {
            matches!(event, SimSoundEvent::AnimationStarted { sound_id, .. }
                if sound_id.name_in(&rules).eq_ignore_ascii_case("LiftoffSound"))
        })
        .count();
    assert_eq!(sounds, 1, "the launch sound plays once");
}

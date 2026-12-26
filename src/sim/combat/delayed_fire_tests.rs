//! End-to-end tests for Phobos `DelayedFire.*` weapon keys, anim keys,
//! firing-sequence pause, timer/RNG countdown, animation spawning/removal,
//! open-topped transport rules, and snapshot round-trip persistence.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::world_fire::FireVisit;
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids};

fn phobos_rules(weapon_extra: &str, art_extra: &str, extra_sections: &str) -> RuleSet {
    let rules_ini = format!(
        "[General]\nName=Test\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=SOLDIER\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n2=TRUCK\n\
         [Animations]\n0=CHARGEANIM\n1=OPENTOPANIM\n2=KEEPANIM\n\
         [WeaponTypes]\n0=GUN\n1=INSTANTGUN\n\
         [INSTANTGUN]\nDamage=10\nRange=8\nROF=10\nSpeed=100\nOmniFire=yes\nProjectile=PROJ\nWarhead=WH\n\
         [Projectiles]\n0=PROJ\n\
         [Warheads]\n0=WH\n\
         [PROJ]\nInviso=yes\nSubjectToCliffs=no\nSubjectToElevation=no\nSubjectToWalls=no\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [GUN]\nDamage=25\nRange=8\nROF=10\nSpeed=100\nOmniFire=yes\nProjectile=PROJ\nWarhead=WH\n\
         {weapon_extra}\n\
         [FIRER]\nOwner=Americans\nStrength=500\nArmor=none\nSpeed=6\nSight=8\nTurret=yes\nPrimary=GUN\n\
         [SOLDIER]\nOwner=Americans\nStrength=200\nArmor=none\nSpeed=4\nSight=8\nSize=1\nPrimary=GUN\n\
         [TARGET]\nOwner=Russians\nStrength=500\nArmor=none\nSpeed=6\nSight=8\nSecondary=INSTANTGUN\n\
         [TRUCK]\nOwner=Americans\nStrength=400\nArmor=none\nSpeed=8\nSight=8\nPassengers=5\nSizeLimit=3\nOpenTopped=yes\n\
         {extra_sections}"
    );
    let art_ini = IniFile::from_str(&format!(
        "[CHARGEANIM]\nLoopCount=1\nRate=100\n{art_extra}\n\
         [OPENTOPANIM]\nLoopCount=1\nRate=100\n\
         [KEEPANIM]\nLoopCount=1\nRate=100\n"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&rules_ini),
        &art_ini,
    )
    .expect("rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("CHARGEANIM", 8);
    art.bind_anim_frame_count_for_test("OPENTOPANIM", 8);
    art.bind_anim_frame_count_for_test("KEEPANIM", 8);
    rules.install_art_fixture(art);
    rules.set_phobos_for_test(true);
    rules
}

fn spawn_pair(rules: &RuleSet, seed: u64) -> (Simulation, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, seed);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 22, 20, 0, rules)
        .expect("target");
    let mut effects = FrameEffects::default();
    sim.assign_target_represented(firer, Some(TargetKind::Entity(target)), rules, &mut effects)
        .expect("assign target");
    // Face target directly so facing never delays the shot.
    let half = crate::util::fixed_math::SimFixed::from_num(0.5);
    let dir = crate::sim::movement::turret::facing_toward_lepton(
        20, 20, half, half, 22, 20, half, half,
    );
    let frame = sim.session.binary_frame();
    sim.substrate
        .entities
        .body_facing_mut_for_test(firer)
        .unwrap()
        .snap(dir, frame);
    (sim, firer, target)
}

fn tick_unit_fire(sim: &mut Simulation, rules: &RuleSet, firer: u64) {
    let mut effects = FrameEffects::default();
    let _ = sim.commit_fire_visit(FireVisit::UnitTarget(firer), rules, None, &mut effects);
}

#[test]
fn weapon_and_anim_delayed_fire_rules_parse_and_hash_under_phobos() {
    let mut rules = phobos_rules(
        "DelayedFire.Duration=4,9\n\
         DelayedFire.OnlyOnInitialBurst=yes\n\
         DelayedFire.SkipInTransport=yes\n\
         DelayedFire.Animation=CHARGEANIM\n\
         DelayedFire.OpenToppedAnimation=OPENTOPANIM\n\
         DelayedFire.AnimIsAttached=yes\n\
         DelayedFire.CenterAnimOnFirer=yes\n\
         DelayedFire.RemoveAnimOnNoDelay=yes\n\
         DelayedFire.PauseFiringSequence=yes\n\
         DelayedFire.AnimOffset=12,-34,56\n\
         DelayedFire.AnimOnTurret=no\n",
        "DelayedFireRemoveOnNoDelay=yes\n",
        "",
    );

    let weapon = rules.weapon("GUN").expect("GUN");
    let df = weapon.delayed_fire(true).expect("delayed_fire config");
    assert_eq!(df.duration.map(|p| (p.low, p.high, p.is_single())), Some((4, 9, false)));
    assert!(df.only_on_initial_burst);
    assert!(df.skip_in_transport);
    assert_eq!(df.animation.as_deref(), Some("CHARGEANIM"));
    assert_eq!(df.open_topped_animation.as_deref(), Some("OPENTOPANIM"));
    assert!(df.anim_is_attached);
    assert!(df.center_anim_on_firer);
    assert!(df.remove_anim_on_no_delay);
    assert!(df.pause_firing_sequence);
    assert_eq!(df.anim_offset, Some([12, -34, 56]));
    assert!(!df.anim_on_turret);

    // Gated off when Phobos is disabled.
    assert!(weapon.delayed_fire(false).is_none());

    let anim_cfg = rules
        .art()
        .anim_runtime_config("CHARGEANIM")
        .expect("CHARGEANIM");
    assert!(anim_cfg.phobos_delayed_fire_remove_on_no_delay);

    // Config hash under Phobos reflects the DelayedFire weapon/anim keys.
    let phobos_hash = rules.simulation_config_hash();
    rules.set_phobos_for_test(false);
    let non_phobos_hash = rules.simulation_config_hash();
    assert_ne!(
        phobos_hash, non_phobos_hash,
        "enabling Phobos must fold DelayedFire weapon and anim keys into simulation_config_hash"
    );
}

#[test]
fn unit_delayed_fire_holds_shot_for_duration_then_fires() {
    let rules = phobos_rules("DelayedFire.Duration=5\n", "", "");
    let (mut sim, firer, target) = spawn_pair(&rules, 0x101);
    let initial_hp = sim.entities().health(target).unwrap().current();

    // Frame 0 starts the 5-frame countdown and withholds the shot.
    for tick in 0..5 {
        sim.session.set_binary_frame_for_test(tick);
        tick_unit_fire(&mut sim, &rules, firer);
        assert_eq!(
            sim.entities().health(target).unwrap().current(),
            initial_hp,
            "tick {tick}: shot must be withheld while DelayedFireTimer runs"
        );
        let state = sim
            .entities()
            .get(firer)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .as_deref()
            .expect("delayed fire state active");
        assert_eq!(state.weapon_index(), 0);
        assert!(state.has_started());
    }

    // Frame 5: timer expires, state clears, and the shot fires (Inviso deals damage).
    sim.session.set_binary_frame_for_test(5);
    tick_unit_fire(&mut sim, &rules, firer);
    assert!(
        sim.entities()
            .get(firer)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .is_none(),
        "delayed fire state clears on shot"
    );
    assert!(
        sim.entities().health(target).unwrap().current() < initial_hp
            || !sim.projectiles.is_empty(),
        "shot must fire once DelayedFire.Duration expires"
    );
}

#[test]
fn delayed_fire_ranged_duration_draws_within_bounds_and_only_on_initial_burst_skips_second_shot() {
    let rules = phobos_rules(
        "Burst=2\nDelayedFire.Duration=3,6\nDelayedFire.OnlyOnInitialBurst=yes\n",
        "",
        "",
    );
    let (mut sim, firer, _target) = spawn_pair(&rules, 0x202);

    // Burst index 0 starts a ranged countdown in [3, 6].
    sim.session.set_binary_frame_for_test(10);
    tick_unit_fire(&mut sim, &rules, firer);
    let drawn = sim
        .entities()
        .get(firer)
        .unwrap()
        .seldom
        .phobos_delayed_fire
        .as_deref()
        .expect("countdown started")
        .timer()
        .duration();
    assert!(
        (3..=6).contains(&drawn),
        "ranged duration must be in 3..=6, got {drawn}"
    );

    // Advance to expiry: burst 0 fires and advances burst index to 1.
    sim.session.set_binary_frame_for_test(10 + drawn as u32);
    tick_unit_fire(&mut sim, &rules, firer);
    assert!(
        sim.entities()
            .get(firer)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .is_none()
    );
    assert_eq!(
        sim.entities().get(firer).unwrap().seldom.weapon_burst.index(),
        1
    );

    // Clear rearm timer so burst index 1 is immediately eligible to fire;
    // OnlyOnInitialBurst=yes must NOT start a second delayed-fire countdown.
    sim.substrate
        .entities
        .rearm_timer_mut_for_test(firer)
        .unwrap()
        .start(0, 0);
    sim.session.set_binary_frame_for_test(10 + drawn as u32 + 1);
    tick_unit_fire(&mut sim, &rules, firer);
    assert!(
        sim.entities()
            .get(firer)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .is_none(),
        "OnlyOnInitialBurst=yes must not delay burst index 1"
    );
}

#[test]
fn delayed_fire_spawns_attached_anim_and_removes_it_on_target_reset_when_configured() {
    // Case A: RemoveAnimOnNoDelay=yes destroys the anim on target reset.
    let rules = phobos_rules(
        "DelayedFire.Duration=8\n\
         DelayedFire.Animation=CHARGEANIM\n\
         DelayedFire.AnimIsAttached=yes\n\
         DelayedFire.CenterAnimOnFirer=yes\n\
         DelayedFire.RemoveAnimOnNoDelay=yes\n\
         DelayedFire.PauseFiringSequence=yes\n",
        "",
        "",
    );
    let (mut sim, firer, _target) = spawn_pair(&rules, 0x303);
    sim.session.set_binary_frame_for_test(1);
    tick_unit_fire(&mut sim, &rules, firer);

    let anim_id = {
        let state = sim
            .entities()
            .get(firer)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .as_deref()
            .expect("delayed fire active");
        assert!(state.sequence_paused());
        state.current_anim().expect("CHARGEANIM spawned")
    };
    let anim = sim.substrate.anims.get(anim_id).expect("anim alive");
    assert_eq!(anim.owner_entity(), Some(firer), "AnimIsAttached sets owner");

    // Clearing target calls ResetDelayedFireTimer and destroys the anim.
    let mut effects = FrameEffects::default();
    sim.assign_target_represented(firer, None, &rules, &mut effects)
        .expect("clear target");
    assert!(
        sim.entities()
            .get(firer)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .is_none(),
        "clearing target resets DelayedFire state"
    );
    assert!(
        sim.substrate.anims.get(anim_id).is_none()
            || sim.substrate.pending_delete.contains_object(&anim_id),
        "RemoveAnimOnNoDelay=yes destroys the spawned anim on reset"
    );

    // Case B: Anim-side DelayedFireRemoveOnNoDelay=yes also removes the anim.
    let anim_side_rules = phobos_rules(
        "DelayedFire.Duration=8\nDelayedFire.Animation=CHARGEANIM\n",
        "DelayedFireRemoveOnNoDelay=yes\n",
        "",
    );
    let (mut sim2, firer2, _target2) = spawn_pair(&anim_side_rules, 0x304);
    sim2.session.set_binary_frame_for_test(1);
    tick_unit_fire(&mut sim2, &anim_side_rules, firer2);
    let anim_id2 = sim2
        .entities()
        .get(firer2)
        .unwrap()
        .seldom
        .phobos_delayed_fire
        .as_deref()
        .and_then(|s| s.current_anim())
        .expect("CHARGEANIM spawned");
    let mut effects2 = FrameEffects::default();
    sim2.assign_target_represented(firer2, None, &anim_side_rules, &mut effects2)
        .expect("clear target");
    assert!(
        sim2.substrate.anims.get(anim_id2).is_none()
            || sim2.substrate.pending_delete.contains_object(&anim_id2),
        "AnimType DelayedFireRemoveOnNoDelay=yes destroys the anim on reset"
    );

    // Case C: When neither flag is set, reset clears state but leaves the anim alive.
    let keep_rules = phobos_rules(
        "DelayedFire.Duration=8\nDelayedFire.Animation=KEEPANIM\n",
        "",
        "",
    );
    let (mut sim3, firer3, _target3) = spawn_pair(&keep_rules, 0x305);
    sim3.session.set_binary_frame_for_test(1);
    tick_unit_fire(&mut sim3, &keep_rules, firer3);
    let anim_id3 = sim3
        .entities()
        .get(firer3)
        .unwrap()
        .seldom
        .phobos_delayed_fire
        .as_deref()
        .and_then(|s| s.current_anim())
        .expect("KEEPANIM spawned");
    let mut effects3 = FrameEffects::default();
    sim3.assign_target_represented(firer3, None, &keep_rules, &mut effects3)
        .expect("clear target");
    assert!(
        sim3.substrate.anims.get(anim_id3).is_some()
            && !sim3.substrate.pending_delete.contains_object(&anim_id3),
        "without RemoveAnimOnNoDelay, reset keeps the anim playing"
    );
}

#[test]
fn delayed_fire_pause_holds_infantry_stage_step_and_open_topped_flags_work() {
    // Verify stage_step respects PauseFiringSequence.
    let rules = phobos_rules(
        "DelayedFire.Duration=5\nDelayedFire.PauseFiringSequence=yes\n",
        "",
        "",
    );
    let (mut sim, firer, _target) = spawn_pair(&rules, 0x404);
    sim.substrate
        .entities
        .stage_mut_for_test(firer)
        .unwrap()
        .restart(0, 1, 1);
    sim.session.set_binary_frame_for_test(1);
    tick_unit_fire(&mut sim, &rules, firer);
    assert!(
        crate::sim::combat::delayed_fire::is_firing_sequence_paused(
            sim.entities().get(firer).unwrap()
        )
    );
    let slot = sim.substrate.entities.slot_of(firer).unwrap();
    let stage_before = sim.substrate.entities.stage_at(slot).value();
    crate::sim::world::techno_ai::common_body::stage_step(
        &mut sim.substrate.entities,
        2,
        firer,
    );
    let stage_after = sim.substrate.entities.stage_at(slot).value();
    assert_eq!(
        stage_before, stage_after,
        "stage_step must not advance while PauseFiringSequence is active"
    );

    // Verify OpenTopped SkipInTransport=yes bypasses DelayedFire.
    let skip_rules = phobos_rules(
        "DelayedFire.Duration=6\nDelayedFire.SkipInTransport=yes\n",
        "",
        "",
    );
    let (mut sim_skip, firer_skip, _target_skip) = spawn_pair(&skip_rules, 0x405);
    let truck = sim_skip
        .spawn_object("TRUCK", "Americans", 20, 22, 0, &skip_rules)
        .expect("truck");
    *sim_skip
        .substrate
        .entities
        .get_mut(firer_skip)
        .unwrap()
        .passenger_role_mut() =
        vera20k_sim_world::sim::passenger_state::PassengerRole::boarded_for_test(truck, true);
    sim_skip.session.set_binary_frame_for_test(1);
    tick_unit_fire(&mut sim_skip, &skip_rules, firer_skip);
    assert!(
        sim_skip
            .entities()
            .get(firer_skip)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .is_none(),
        "SkipInTransport=yes must bypass DelayedFire while in an open-topped transport"
    );

    // Verify OpenToppedAnimation overrides Animation inside an open-topped transport.
    let ot_rules = phobos_rules(
        "DelayedFire.Duration=6\n\
         DelayedFire.Animation=CHARGEANIM\n\
         DelayedFire.OpenToppedAnimation=OPENTOPANIM\n",
        "",
        "",
    );
    let (mut sim_ot, firer_ot, _target_ot) = spawn_pair(&ot_rules, 0x406);
    let truck_ot = sim_ot
        .spawn_object("TRUCK", "Americans", 20, 22, 0, &ot_rules)
        .expect("truck");
    *sim_ot
        .substrate
        .entities
        .get_mut(firer_ot)
        .unwrap()
        .passenger_role_mut() =
        vera20k_sim_world::sim::passenger_state::PassengerRole::boarded_for_test(truck_ot, true);
    sim_ot.session.set_binary_frame_for_test(1);
    tick_unit_fire(&mut sim_ot, &ot_rules, firer_ot);
    let ot_anim_id = sim_ot
        .entities()
        .get(firer_ot)
        .unwrap()
        .seldom
        .phobos_delayed_fire
        .as_deref()
        .and_then(|s| s.current_anim())
        .expect("open-topped anim spawned");
    let ot_anim = sim_ot.substrate.anims.get(ot_anim_id).expect("anim alive");
    assert_eq!(
        sim_ot.interner.resolve(ot_anim.type_id()),
        "OPENTOPANIM",
        "OpenToppedAnimation must be used inside an open-topped transport"
    );
}

#[test]
fn switching_from_delayed_weapon_to_non_delayed_weapon_resets_state_and_anim() {
    let rules = phobos_rules(
        "DelayedFire.Duration=10\n\
         DelayedFire.Animation=CHARGEANIM\n\
         DelayedFire.RemoveAnimOnNoDelay=yes\n\
         DelayedFire.PauseFiringSequence=yes\n",
        "",
        "",
    );
    let (mut sim, firer, _target) = spawn_pair(&rules, 0x505);

    // Start countdown on delayed Primary weapon (index 0).
    sim.session.set_binary_frame_for_test(1);
    tick_unit_fire(&mut sim, &rules, firer);
    let anim_id = {
        let state = sim
            .entities()
            .get(firer)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .as_deref()
            .expect("delayed fire active on Primary");
        assert!(state.sequence_paused());
        state.current_anim().expect("CHARGEANIM spawned")
    };

    // Directly invoke handle_delayed_fire_with_pause_sequence with non-delayed
    // weapon INSTANTGUN (index 1), simulating a mid-delay weapon switch.
    let instant_weapon = rules.weapon("INSTANTGUN").expect("INSTANTGUN");
    let obj = rules.object("FIRER").expect("FIRER");
    let fire_source = crate::sim::combat::fire_coord::FireSource {
        stable_id: firer,
        category: crate::map::entities::EntityCategory::Unit,
        rx: 20,
        ry: 20,
        sub_x: crate::util::fixed_math::SimFixed::from_num(0.5),
        sub_y: crate::util::fixed_math::SimFixed::from_num(0.5),
        level: 0,
        exact_z_leptons: None,
        hull_facing: crate::sim::movement::FacingClass::new(0, 5),
        barrel_facing: None,
        veterancy: 0,
        garrison_fire_index: None,
        tar_com: None,
    };
    let decision = crate::sim::combat::delayed_fire::handle_delayed_fire_with_pause_sequence(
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
        &sim.houses,
        &fire_source,
        obj,
        1,
        instant_weapon,
        &rules,
    );
    assert_eq!(
        decision,
        crate::sim::combat::delayed_fire::DelayedFireDecision::Proceed
    );
    assert!(
        sim.entities()
            .get(firer)
            .unwrap()
            .seldom
            .phobos_delayed_fire
            .is_none(),
        "switching to a non-delayed weapon must reset prior DelayedFire state"
    );
    assert!(
        sim.substrate.anims.get(anim_id).is_none()
            || sim.substrate.pending_delete.contains_object(&anim_id),
        "switching to a non-delayed weapon must remove the prior RemoveAnimOnNoDelay anim"
    );
}

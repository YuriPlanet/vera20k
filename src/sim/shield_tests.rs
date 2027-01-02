//! Phobos shield damage absorption and recovery regressions.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER};
use crate::sim::game_entity::GameEntity;
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation};

const VERSES: &str = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%";

/// A vehicle whose `TEST` type binds `ShieldType=TestShield`.
fn rules(shield: &str, warhead: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[VehicleTypes]\n0=TEST\n\
         [Warheads]\n0=WH\n\
         [TEST]\nStrength=200\nArmor=heavy\nShieldType=TestShield\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nInitialStrength=100\nArmor=none\n{shield}\n\
         [Animations]\n0=IDLE\n1=IDLE2\n\
         [WH]\nCellSpread=0\nPercentAtMax=1\n{VERSES}\n{warhead}\n"
    ));
    RuleSet::from_ini(&ini).expect("shield fixture rules")
}

fn scene(rules: &RuleSet) -> (Simulation, u64) {
    let mut sim = Simulation::with_seed(1);
    let owner = sim.interner.intern("Neutral");
    let type_ref = sim.interner.intern("TEST");
    let mut entity = GameEntity::test_default(1, "TEST", "Neutral", 10, 10);
    entity.set_owner_for_test(owner);
    entity.set_type_ref_for_test(type_ref);
    let shield = rules.shield_type("TestShield").expect("fixture type");
    entity.seldom.shield = Some(Box::new(ShieldState::new(
        "TestShield".to_owned(),
        shield.initial_strength(),
        shield.strength(),
    )));
    sim.substrate.entities.insert(entity);
    sim.substrate
        .entities
        .health_mut_for_test(1)
        .unwrap()
        .set_for_test(200);
    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    (sim, 1)
}

fn hit(sim: &mut Simulation, rules: &RuleSet, damage: i32) {
    let warhead = sim.interner.intern("WH");
    sim.commit_noncombat_aoe_hits(
        rules,
        None,
        &[EntityDamageEvent::area(
            1,
            damage,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
        )],
        &mut FrameEffects::default(),
    );
}

fn shield(sim: &Simulation) -> &ShieldState {
    sim.substrate
        .entities
        .get(1)
        .unwrap()
        .seldom
        .shield
        .as_ref()
        .unwrap()
}

fn points(sim: &Simulation, id: u64) -> i32 {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .seldom
        .shield
        .as_ref()
        .unwrap()
        .hp()
}

/// `ShieldType.SelfHealing.EnabledBy` names owner buildings, not the shield
/// object's own techno type; a deactivated provider also pauses the clock.
#[test]
fn enabled_by_checks_the_owners_building_and_pauses_when_offline() {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=TEST\n\
         [BuildingTypes]\n0=GAPOWR\n\
         [TEST]\nStrength=200\nArmor=heavy\nShieldType=TestShield\n\
         [GAPOWR]\nStrength=1000\nArmor=heavy\nPower=100\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nInitialStrength=100\nArmor=none\n\
         SelfHealing=0.25\nSelfHealing.Rate=0.1\nSelfHealing.EnabledBy=GAPOWR\n"
    )))
    .expect("enabled-by fixture rules");
    let mut sim = Simulation::with_seed(1);
    let vehicle = sim
        .spawn_object("TEST", "Neutral", 10, 10, 0, &rules)
        .expect("fixture vehicle");
    let owner = sim.substrate.entities.get(vehicle).unwrap().owner();
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, false, 0, 10,
        ));
    sim.substrate
        .entities
        .get_mut(vehicle)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);
    sim.session.set_binary_frame_for_test(0);

    tick_world(&mut sim, &rules, vehicle);
    assert_eq!(points(&sim, vehicle), 40, "no enabling building yet");

    let power = sim
        .spawn_object("GAPOWR", "Neutral", 20, 20, 0, &rules)
        .expect("fixture provider");
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![power]);
    sim.power_states.map_mut_for_test().insert(
        owner,
        crate::sim::power_system::PowerState::settled_for_test(),
    );

    tick_world(&mut sim, &rules, vehicle);
    sim.session.set_binary_frame_for_test(90);
    tick_world(&mut sim, &rules, vehicle);
    assert_eq!(
        points(&sim, vehicle),
        65,
        "the owned builder enables healing"
    );

    sim.substrate
        .entities
        .status_mut_for_test(power)
        .unwrap()
        .deactivated_mut_for_test()
        .set_for_test(true);
    sim.session.set_binary_frame_for_test(120);
    tick_world(&mut sim, &rules, vehicle);
    assert_eq!(points(&sim, vehicle), 65, "offline provider pauses healing");

    sim.substrate
        .entities
        .status_mut_for_test(power)
        .unwrap()
        .deactivated_mut_for_test()
        .set_for_test(false);
    sim.session.set_binary_frame_for_test(150);
    tick_world(&mut sim, &rules, vehicle);
    sim.session.set_binary_frame_for_test(200);
    tick_world(&mut sim, &rules, vehicle);
    assert_eq!(
        points(&sim, vehicle),
        65,
        "the paused clock has not ripened"
    );
    sim.session.set_binary_frame_for_test(210);
    tick_world(&mut sim, &rules, vehicle);
    assert_eq!(
        points(&sim, vehicle),
        90,
        "the paused clock resumes its remainder"
    );
}

#[test]
fn an_unresolved_warhead_break_weapon_falls_back_to_the_shield_type() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n\
         [TEST]\nStrength=200\nArmor=heavy\nPrimary=RealBreak\n\
         [Warheads]\n0=TestWH\n\
         [TestWH]\nShield.BreakWeapon=NoSuchWeapon\n\
         [WeaponTypes]\n0=RealBreak\n\
         [RealBreak]\nDamage=1\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nBreakWeapon=RealBreak\n",
    ))
    .expect("break weapon fixture rules");
    let warhead = rules.warhead("TestWH").expect("fixture warhead");
    let ty = rules.shield_type("TestShield").expect("fixture shield");
    assert!(rules.weapon("RealBreak").is_some(), "fixture weapon parsed");
    assert_eq!(
        ty.break_weapon(),
        Some("RealBreak"),
        "shield type weapon parsed"
    );
    assert_eq!(
        super::break_weapon_name(&rules, &warhead.shield, ty),
        Some("RealBreak".to_owned())
    );
}

/// `SetRespawn`: a warhead weapon token that does not resolve is null in
/// Phobos and falls back to the shield type's `Respawn.Weapon`.
#[test]
fn an_unresolved_warhead_respawn_weapon_falls_back_to_the_shield_type() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n\
         [TEST]\nStrength=200\nArmor=heavy\nPrimary=RealRespawn\n\
         [WeaponTypes]\n0=RealRespawn\n\
         [RealRespawn]\nDamage=1\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nRespawn=0.5\nRespawn.Rate=0.1\nRespawn.Weapon=RealRespawn\n",
    ))
    .expect("respawn weapon fixture rules");
    let ty = rules.shield_type("TestShield").expect("fixture shield");
    assert!(
        rules.weapon("RealRespawn").is_some(),
        "fixture weapon parsed"
    );
    let mut state = ShieldState::new("TestShield".to_owned(), 100, 100);
    state.set_respawn(
        &rules,
        ty,
        0,
        100,
        0.5,
        1,
        false,
        0,
        true,
        Vec::new(),
        Some("NoSuchWeapon".to_owned()),
    );
    assert_eq!(
        state
            .respawn_modifier()
            .as_ref()
            .and_then(|modifier| modifier.weapon().as_deref()),
        Some("RealRespawn")
    );
}

#[test]
fn sinking_object_drops_its_shield() {
    let rules = rules("SelfHealing=0.25\nSelfHealing.Rate=0.1", "");
    let (mut sim, _) = scene(&rules);
    *sim.substrate.entities.get_mut(1).unwrap().sinking_mut() =
        crate::sim::world::SinkingState::active_for_test();
    tick_world(&mut sim, &rules, 1);
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .shield
            .is_none()
    );
}

fn tick_world(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let mut effects = FrameEffects::default();
    let scope_depth = sim.object_placement_scope_depth();
    let mut world = super::ShieldWorld {
        object_placement_scope_depth: scope_depth,
        substrate: &mut sim.substrate,
        interner: &mut sim.interner,
        terrain_objects: &mut sim.terrain_objects,
        ore_growth_config: &sim.ore_growth_config,
        ore_growth_state: &mut sim.ore_growth_state,
        houses: &sim.houses,
        house_alliances: &sim.house_alliances,
        session: &sim.session,
        rng: &mut sim.scenario_rng,
        native_unique_ids: &mut sim.native_unique_ids,
        lifecycle_test_events: &mut sim.lifecycle_test_events,
        sounds: &mut sim.sound_events,
        projectiles: &mut sim.projectiles,
        resolved_terrain: &mut sim.map.resolved_terrain,
        shared_cell_dummy: &sim.map.shared_cell_dummy,
        overlay_grid: &mut sim.map.overlay_grid,
        smudge_grid_slot: &mut sim.map.smudge_grid,
        dirty_cells: &mut sim.dirty_cells,
        alpha_shapes: &mut sim.alpha_shapes,
        fog: &mut sim.fog,
        expiry_listeners: &mut sim.expiry_listeners,
        power_states: &sim.power_states,
    };
    let emissions = super::tick(&mut world, id, rules);
    drop(world);
    let detonations =
        super::shield_break_detonations(&mut sim.interner, emissions.into_shots(), rules);
    sim.commit_projectile_detonations(rules, None, &detonations, &mut effects);
}
fn health(sim: &Simulation) -> i32 {
    sim.substrate.entities.health(1).unwrap().current()
}

#[test]
fn self_healing_restores_points_on_its_rate() {
    let rules = rules("SelfHealing=0.25\nSelfHealing.Rate=0.2", "");
    let (mut sim, _) = scene(&rules);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);
    sim.session.set_binary_frame_for_test(0);

    tick_world(&mut sim, &rules, 1);
    assert_eq!(shield(&sim).hp(), 40, "the first visit starts the timer");
    sim.session.set_binary_frame_for_test(180);
    tick_world(&mut sim, &rules, 1);
    assert_eq!(shield(&sim).hp(), 65, "0.2 minutes = 180 frames adds 25");
}

fn temporal_shield_scene() -> (RuleSet, Simulation, u64, u64) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=TEST\n1=WARPER\n\
         [Warheads]\n0=WH\n1=WarpWH\n\
         [TEST]\nStrength=200\nArmor=heavy\nShieldType=TestShield\n\
         [WARPER]\nStrength=100\nPrimary=Beam\n\
         [Beam]\nDamage=1\nWarhead=WarpWH\n\
         [WarpWH]\nTemporal=yes\n{VERSES}\n[WH]\n{VERSES}\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nSelfHealing=0.25\nSelfHealing.Rate=0.1\nRespawn=0.5\nRespawn.Rate=0.1\n"
    ))).unwrap();
    let mut sim = Simulation::with_seed(1);
    let target = sim
        .spawn_object("TEST", "Neutral", 10, 10, 0, &rules)
        .unwrap();
    let warper = sim
        .spawn_object("WARPER", "Neutral", 11, 10, 0, &rules)
        .unwrap();
    (rules, sim, target, warper)
}

/// TemporalClass::Update's Phobos hook calls `ShieldClass::AI_Temporal`;
/// the frozen leaf then skips Techno AI (`UnitClass::AI @ 0x736204`).
#[test]
fn temporal_freeze_preserves_recovery_time_until_the_object_resumes() {
    let (rules, mut sim, target, warper) = temporal_shield_scene();
    let points = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(target)
            .unwrap()
            .seldom
            .shield
            .as_ref()
            .unwrap()
            .hp()
    };
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);
    tick_world(&mut sim, &rules, target);
    sim.session.set_binary_frame_for_test(30);
    sim.temporal_initiate_warp(
        warper,
        Some(target),
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    let (target_entity, target_status) = sim.substrate.entities.get_with_status(target).unwrap();
    assert!(target_entity.ai_frozen(target_status));
    sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
    sim.session.set_binary_frame_for_test(300);
    sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
    assert_eq!(
        points(&sim),
        40,
        "recovery stayed paused throughout the warp"
    );
    Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        warper,
        rules.ares_form(),
    );
    sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
    sim.session.set_binary_frame_for_test(359);
    tick_world(&mut sim, &rules, target);
    assert_eq!(points(&sim), 40, "the saved recovery time has not elapsed");
    sim.session.set_binary_frame_for_test(360);
    tick_world(&mut sim, &rules, target);
    assert_eq!(points(&sim), 65, "recovery resumes at the saved deadline");
}

#[test]
fn thawed_target_resumes_shield_recovery_under_a_living_erase_head() {
    let (rules, mut sim, target, warper) = temporal_shield_scene();
    hit(&mut sim, &rules, 60);
    tick_world(&mut sim, &rules, target);
    sim.session.set_binary_frame_for_test(30);
    sim.temporal_initiate_warp(
        warper,
        Some(target),
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
    assert!(shield(&sim).temporal());

    sim.session.set_binary_frame_for_test(300);
    sim.substrate
        .entities
        .status_mut_for_test(target)
        .unwrap()
        .set_warped_out_for_test(false);
    sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
    assert_eq!(
        sim.substrate
            .entities
            .get(target)
            .unwrap()
            .temporal()
            .chain_head(),
        Some(warper)
    );
    assert!(!shield(&sim).temporal());
    sim.session.set_binary_frame_for_test(360);
    sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
    assert_eq!(shield(&sim).hp(), 65);
}

#[test]
fn the_dispatched_receiver_returns_the_damage_left_by_the_shield() {
    use crate::sim::combat::{combat_aoe::AreaDamageReceiver, world_receiver};
    let rules = rules("", "");
    let (mut sim, _) = scene(&rules);
    let warhead = sim.interner.intern("WH");
    let event = EntityDamageEvent::area(1, 40, 0, RAD_NO_ATTACKER, None, warhead);
    let (_, packet) = world_receiver::commit_receiver(
        &mut sim,
        &mut world_receiver::ReceiverRun::default(),
        AreaDamageReceiver::Entity(event),
        &rules,
        None,
        &mut Vec::new(),
    );
    assert_eq!(packet, 0);
    assert_eq!(health(&sim), 200);
    assert_eq!(
        shield(&sim).hp(),
        60,
        "one receiver absorbed the 40-point hit once"
    );
}

/// `IsBrokenAndNonRespawning` gates the shield bar: a broken shield with no
/// `Respawn=` draw is suppressed, a respawning one keeps its empty bar.
#[test]
fn a_broken_shield_draws_only_while_it_can_respawn() {
    let fixed = rules("Respawn=0", "");
    let ty = fixed.shield_type("TestShield").unwrap();
    let mut state = ShieldState::new("TestShield".to_owned(), 100, 100);
    state.fill(0);
    assert!(state.broken_non_respawning(ty, 0));

    let respawning = rules("Respawn=0.5", "");
    let ty = respawning.shield_type("TestShield").unwrap();
    assert!(!state.broken_non_respawning(ty, 0));
}

/// ShieldClass::CanBePenetrated checks the Psychedelic arm before the
/// generic Shield.Penetrate flag (Phobos b90ab4bc, receive hook 0x701900).
#[test]
fn a_berserk_immune_shield_absorbs_a_normally_penetrating_psychedelic_hit() {
    let rules = rules(
        "ImmuneToBerserk=yes",
        "Psychedelic=yes\nShield.Penetrate=yes",
    );
    let (mut sim, _) = scene(&rules);
    hit(&mut sim, &rules, 40);
    assert_eq!(shield(&sim).hp(), 60, "the shield intercepts the packet");
    assert_eq!(health(&sim), 200);
}

/// Phobos's active-shield receive arm restarts both recovery timers before
/// the separate non-Psychedelic fallback (Hooks.ReceiveDamage.cpp:153..177).
#[test]
fn absorbed_psychedelic_damage_restarts_both_combat_delays() {
    let rules = rules(
        "ImmuneToBerserk=yes\nSelfHealing=0.25\nSelfHealing.Rate=0.1\n\
         SelfHealing.RestartInCombatDelay=10\nRespawn.RestartInCombatDelay=7",
        "Psychedelic=yes\nShield.Penetrate=yes",
    );
    let (mut sim, _) = scene(&rules);
    hit(&mut sim, &rules, 40);
    sim.session.set_binary_frame_for_test(30);
    hit(&mut sim, &rules, 20);
    assert_eq!(shield(&sim).hp(), 40);
    assert_eq!(
        shield(&sim)
            .timers()
            .self_healing_combat_restart
            .timer()
            .remaining(30),
        10,
    );
    assert_eq!(
        shield(&sim)
            .timers()
            .respawn_combat_restart
            .timer()
            .remaining(30),
        7,
    );
    sim.session.set_binary_frame_for_test(40);
    tick_world(&mut sim, &rules, 1);
    sim.session.set_binary_frame_for_test(129);
    tick_world(&mut sim, &rules, 1);
    assert_eq!(
        shield(&sim).hp(),
        40,
        "the restarted healing rate is not due"
    );
    sim.session.set_binary_frame_for_test(130);
    tick_world(&mut sim, &rules, 1);
    assert_eq!(shield(&sim).hp(), 65);
}

/// `ShieldClass::ReceiveDamage` emits `FlashbangWarheadAt` only when both
/// the shield type and the warhead opt in; the fixed size wins over the
/// doubled absorbed damage.
#[test]
fn an_absorbed_hit_emits_the_shield_hit_flash() {
    let rules = rules("HitFlash=yes\nHitFlash.FixedSize=30", "Shield.HitFlash=yes");
    let (mut sim, _) = scene(&rules);
    hit(&mut sim, &rules, 40);
    assert!(matches!(
        sim.combat_light_requests.iter().next(),
        Some(crate::sim::combat::CombatLightRequest::ShieldHitFlash {
            base_size: 30,
            flags: 0,
            ..
        })
    ));
}

/// Phobos `IdleAnim` is attached while the shield lives, `UpdateIdleAnim`
/// replaces it when the `Damageable` band changes, and a broken shield
/// removes it.
#[test]
fn idle_anim_is_created_switched_and_removed() {
    let mut rules = rules("IdleAnim=IDLE\nIdleAnim.ConditionYellow=IDLE2", "");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[IDLE]\nRate=100\n[IDLE2]\nRate=100\n",
    ));
    art.bind_anim_frame_count_for_test("IDLE", 1);
    art.bind_anim_frame_count_for_test("IDLE2", 1);
    rules.replace_art_registry_for_test(art);
    let (mut sim, _) = scene(&rules);
    sim.session.set_map_width_for_test(16);
    sim.session.set_map_height_for_test(16);
    sim.session.set_binary_frame_for_test(0);

    tick_world(&mut sim, &rules, 1);
    let first = shield(&sim).idle_anim().expect("the idle anim is attached");
    assert_eq!(shield(&sim).idle_anim_name().as_deref(), Some("IDLE"));
    assert!(sim.substrate.anims.get(first).is_some());

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(50);
    tick_world(&mut sim, &rules, 1);
    let second = shield(&sim)
        .idle_anim()
        .expect("the yellow anim is attached");
    assert_ne!(first, second);
    assert_eq!(shield(&sim).idle_anim_name().as_deref(), Some("IDLE2"));
    assert!(sim.substrate.anims.get(first).is_none());

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(0);
    tick_world(&mut sim, &rules, 1);
    assert!(shield(&sim).idle_anim().is_none());
    assert!(shield(&sim).idle_anim_name().is_none());
    assert!(sim.substrate.anims.get(second).is_none());
}

#[test]
fn idle_anim_detach_on_cloak_removes_and_restores_the_anim() {
    let mut rules = rules("IdleAnim=IDLE", "");
    let mut art =
        crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str("[IDLE]\nRate=100\n"));
    art.bind_anim_frame_count_for_test("IDLE", 1);
    rules.replace_art_registry_for_test(art);
    let (mut sim, _) = scene(&rules);
    sim.session.set_map_width_for_test(16);
    sim.session.set_map_height_for_test(16);
    sim.session.set_binary_frame_for_test(0);
    tick_world(&mut sim, &rules, 1);
    let anim = shield(&sim).idle_anim().expect("idle anim starts attached");

    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    sim.substrate.entities.set_cloak_for_test(1, Some(cloak));
    tick_world(&mut sim, &rules, 1);
    assert!(shield(&sim).idle_anim().is_none());
    assert!(sim.substrate.anims.get(anim).is_none());

    sim.substrate
        .entities
        .update_cloak(1, |cloak| cloak.set_state_for_test(0))
        .unwrap();
    tick_world(&mut sim, &rules, 1);
    let restored = shield(&sim)
        .idle_anim()
        .expect("decloaking recreates the idle anim");
    assert!(sim.substrate.anims.get(restored).is_some());
}

/// `WarheadTypeExt::ApplyShieldModifiers` calls `ShieldClass::KillAnim` when
/// `Shield.RemoveTypes` removes the shield, which must also uninit the owner's
/// attached animation, not only clear the shield pointer.
#[test]
fn removing_a_shield_kills_its_idle_animation() {
    let mut rules = rules("IdleAnim=IDLE", "Shield.RemoveTypes=TestShield");
    let mut art =
        crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str("[IDLE]\nRate=100\n"));
    art.bind_anim_frame_count_for_test("IDLE", 1);
    rules.replace_art_registry_for_test(art);
    let (mut sim, _) = scene(&rules);
    sim.session.set_map_width_for_test(16);
    sim.session.set_map_height_for_test(16);
    sim.session.set_binary_frame_for_test(0);
    tick_world(&mut sim, &rules, 1);
    let anim = shield(&sim).idle_anim().expect("the idle anim is attached");

    let warhead = rules.warhead("WH").expect("fixture warhead");
    let scope_depth = sim.object_placement_scope_depth();
    let mut world = super::ShieldWorld {
        object_placement_scope_depth: scope_depth,
        substrate: &mut sim.substrate,
        interner: &mut sim.interner,
        terrain_objects: &mut sim.terrain_objects,
        ore_growth_config: &sim.ore_growth_config,
        ore_growth_state: &mut sim.ore_growth_state,
        houses: &sim.houses,
        house_alliances: &sim.house_alliances,
        session: &sim.session,
        rng: &mut sim.scenario_rng,
        native_unique_ids: &mut sim.native_unique_ids,
        lifecycle_test_events: &mut sim.lifecycle_test_events,
        sounds: &mut sim.sound_events,
        projectiles: &mut sim.projectiles,
        resolved_terrain: &mut sim.map.resolved_terrain,
        shared_cell_dummy: &sim.map.shared_cell_dummy,
        overlay_grid: &mut sim.map.overlay_grid,
        smudge_grid_slot: &mut sim.map.smudge_grid,
        dirty_cells: &mut sim.dirty_cells,
        alpha_shapes: &mut sim.alpha_shapes,
        fog: &mut sim.fog,
        expiry_listeners: &mut sim.expiry_listeners,
        power_states: &sim.power_states,
    };
    super::apply_shield_modifiers(&mut world, &rules, warhead, 1);
    drop(world);

    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .shield
            .is_none()
    );
    assert!(sim.substrate.anims.get(anim).is_none());
}

/// `AI_Temporal` and `OnlineCheck` apply the type's `AttachedAnimFlag` to the
/// idle animation instead of leaving it running through a freeze or outage.
#[test]
fn idle_anim_offline_and_temporal_actions_hide_it() {
    let mut rules = rules(
        "IdleAnim=IDLE\nIdleAnim.OfflineAction=hides\nIdleAnim.TemporalAction=hides",
        "",
    );
    let mut art =
        crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str("[IDLE]\nRate=100\n"));
    art.bind_anim_frame_count_for_test("IDLE", 1);
    rules.replace_art_registry_for_test(art);
    let (mut sim, _) = scene(&rules);
    sim.session.set_map_width_for_test(16);
    sim.session.set_map_height_for_test(16);
    sim.session.set_binary_frame_for_test(0);

    tick_world(&mut sim, &rules, 1);
    let anim = shield(&sim).idle_anim().expect("the idle anim is attached");

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .go_offline();
    tick_world(&mut sim, &rules, 1);
    assert!(shield(&sim).idle_anim().is_none());
    assert!(sim.substrate.anims.get(anim).is_none());

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .go_online();
    tick_world(&mut sim, &rules, 1);
    let anim = shield(&sim).idle_anim().expect("online restores the anim");

    let ty = rules.shield_type("TestShield").expect("fixture type");
    let mut state = shield(&sim).clone();
    let scope_depth = sim.object_placement_scope_depth();
    let mut world = super::ShieldWorld {
        object_placement_scope_depth: scope_depth,
        substrate: &mut sim.substrate,
        interner: &mut sim.interner,
        terrain_objects: &mut sim.terrain_objects,
        ore_growth_config: &sim.ore_growth_config,
        ore_growth_state: &mut sim.ore_growth_state,
        houses: &sim.houses,
        house_alliances: &sim.house_alliances,
        session: &sim.session,
        rng: &mut sim.scenario_rng,
        native_unique_ids: &mut sim.native_unique_ids,
        lifecycle_test_events: &mut sim.lifecycle_test_events,
        sounds: &mut sim.sound_events,
        projectiles: &mut sim.projectiles,
        resolved_terrain: &mut sim.map.resolved_terrain,
        shared_cell_dummy: &sim.map.shared_cell_dummy,
        overlay_grid: &mut sim.map.overlay_grid,
        smudge_grid_slot: &mut sim.map.smudge_grid,
        dirty_cells: &mut sim.dirty_cells,
        alpha_shapes: &mut sim.alpha_shapes,
        fog: &mut sim.fog,
        expiry_listeners: &mut sim.expiry_listeners,
        power_states: &sim.power_states,
    };
    super::apply_temporal_idle_action(&mut world, ty, &mut state);
    assert!(state.idle_anim().is_none());
    assert!(sim.substrate.anims.get(anim).is_none());
}

/// `TechnoClass_ReplaceArmorWithShields`: an active shield answers with
/// its own armour, while `Shield.Penetrate` exposes the techno armour.
#[test]
fn an_active_shield_replaces_the_target_armor() {
    let active_rules = rules("Armor=steel", "");
    let (sim, _) = scene(&active_rules);
    let warhead = active_rules.warhead("WH").expect("fixture warhead");
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        super::warhead_armor_for_target(&sim.interner, &active_rules, entity, warhead).index(),
        crate::rules::armor::armor_index("steel").index()
    );

    let piercing_rules = rules("Armor=steel", "Shield.Penetrate=yes");
    let (sim, _) = scene(&piercing_rules);
    let warhead = piercing_rules.warhead("WH").expect("fixture warhead");
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        super::warhead_armor_for_target(&sim.interner, &piercing_rules, entity, warhead).index(),
        crate::rules::armor::armor_index("heavy").index()
    );
}

/// House/Temporal gates zero the calculated packet, but the shared bounds
/// still apply (Phobos ShieldClass.cpp:204..244, receive hook 0x701900).
#[test]
fn a_temporal_warhead_still_applies_the_minimum_shield_damage() {
    let rules = rules("ReceivedDamage.Minimum=10", "Temporal=yes");
    let (mut sim, _) = scene(&rules);
    hit(&mut sim, &rules, 40);
    assert_eq!(shield(&sim).hp(), 90);
    assert_eq!(health(&sim), 200);
}

fn conversion_rules(shield_keys: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=TEST\n1=TEST2\n2=PLAIN\n\
         [TEST]\nStrength=200\nArmor=heavy\nShieldType=TestShield\n\
         [TEST2]\nStrength=200\nArmor=heavy\nShieldType=NewShield\n\
         [PLAIN]\nStrength=200\nArmor=heavy\n\
         [ShieldTypes]\n0=TestShield\n1=NewShield\n\
         [TestShield]\nStrength=100\nInitialStrength=100\nArmor=none\n{shield_keys}\n\
         [NewShield]\nStrength=200\nInitialStrength=200\nArmor=none\n"
    )))
    .expect("conversion fixture rules")
}

/// `ConvertCheck` scales `HP` without clamping it to the new `Strength`, and
/// an empty `SelfHealing.EnabledBy` turns the saved flag back on.
#[test]
fn a_retype_keeps_points_above_strength_and_restores_an_empty_enabled_by() {
    let rules = conversion_rules("AllowTransfer=no");
    let old = rules
        .shield_type("TestShield")
        .expect("fixture old type")
        .clone();
    let new = rules
        .shield_type("NewShield")
        .expect("fixture new type")
        .clone();
    let mut state = ShieldState::new(
        "TestShield".to_owned(),
        old.initial_strength(),
        old.strength(),
    );
    state.fill(150);
    state.allow_self_healing(false);

    state.retype(&old, &new, 0);

    assert_eq!(
        state.hp(),
        300,
        "150/100 becomes 300/200, above Strength=200"
    );
    assert!(
        state.self_healing_enabled(),
        "empty EnabledBy sets the flag"
    );
}

/// `ShieldClass::ConvertCheck`: with `AllowTransfer` off, the shield adopts
/// the destination type and scales its points by the two strengths
/// (`ShieldClass.cpp:ConvertCheck`).
#[test]
fn a_non_transferring_shield_retypes_and_scales_on_conversion() {
    let rules = conversion_rules("AllowTransfer=no");
    let (mut sim, _) = scene(&rules);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);

    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        Some("NewShield"),
    );

    assert_eq!(shield(&sim).type_name(), "NewShield");
    assert_eq!(shield(&sim).hp(), 80, "40/100 becomes 80/200");
}

/// The production Ares type-conversion entry, not the shield helper, binds
/// the destination object's `ShieldType=NewShield` when `AllowTransfer=no`.
/// The old bug looked up a shield type named after the object type (`TEST2`)
/// and silently dropped the shield.
#[test]
fn the_conversion_entry_binds_the_destination_types_shield() {
    let rules = conversion_rules("AllowTransfer=no");
    let (mut sim, _) = scene(&rules);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);
    let target = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: "TEST2".to_owned(),
    };

    assert!(sim.convert_techno_type(1, &target, &rules, &mut FrameEffects::default()));
    assert_eq!(shield(&sim).type_name(), "NewShield");
    assert_eq!(shield(&sim).hp(), 80, "40/100 becomes 80/200");
}

/// `SyncShieldToAnother`: an attached source shield moves intact when
/// `AllowTransfer` admits it, and a non-transferring one retypes to the
/// destination type's shield on the receiving object.
#[test]
fn sync_shield_to_another_moves_or_retypes_on_the_destination() {
    let rules = conversion_rules("AllowTransfer=yes");
    let (mut sim, _) = scene(&rules);
    add_conversion_target(&mut sim, 2, "TEST2");
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);
    super::sync_shield_to_another(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame() as i32,
        1,
        2,
        &rules,
    );
    let destination = sim
        .substrate
        .entities
        .get(2)
        .unwrap()
        .seldom
        .shield
        .as_ref()
        .expect("the transferred shield");
    assert_eq!(destination.type_name(), "TestShield");
    assert_eq!(destination.hp(), 40);

    let rules = conversion_rules("AllowTransfer=no");
    let (mut sim, _) = scene(&rules);
    add_conversion_target(&mut sim, 2, "TEST2");
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);
    super::sync_shield_to_another(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame() as i32,
        1,
        2,
        &rules,
    );
    let destination = sim
        .substrate
        .entities
        .get(2)
        .unwrap()
        .seldom
        .shield
        .as_ref()
        .expect("the retyped shield");
    assert_eq!(destination.type_name(), "NewShield");
    assert_eq!(destination.hp(), 80, "40/100 becomes 80/200");
}

fn add_conversion_target(sim: &mut Simulation, id: u64, type_name: &str) {
    let owner = sim.interner.intern("Neutral");
    let type_ref = sim.interner.intern(type_name);
    let mut entity = GameEntity::test_default(id, type_name, "Neutral", 11, 10);
    entity.set_owner_for_test(owner);
    entity.set_type_ref_for_test(type_ref);
    sim.substrate.entities.insert(entity);
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(200);
    let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
}

/// `AllowTransfer=yes`: the old type survives a type conversion unchanged,
/// while `AllowTransfer.Convert=no` still forces the retype.
#[test]
fn allow_transfer_keeps_the_old_shield_and_convert_can_override_it() {
    let rules = conversion_rules("AllowTransfer=yes");
    let (mut sim, _) = scene(&rules);
    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        Some("NewShield"),
    );
    assert_eq!(shield(&sim).type_name(), "TestShield");

    let rules = conversion_rules("AllowTransfer=yes\nAllowTransfer.Convert=no");
    let (mut sim, _) = scene(&rules);
    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        Some("NewShield"),
    );
    assert_eq!(shield(&sim).type_name(), "NewShield");
}

/// `ConvertCheck` tests `SelfHealing.EnabledBy` on the type the shield keeps:
/// an old type with a non-empty list does not inherit the destination's empty
/// list when `AllowTransfer` keeps it.
#[test]
fn allow_transfer_keeps_the_old_types_self_healing_rule() {
    let rules = conversion_rules("AllowTransfer=yes\nSelfHealing.EnabledBy=GAPOWR");
    let (mut sim, _) = scene(&rules);
    let state = sim
        .substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap();
    state.fill(40);
    state.allow_self_healing(false);

    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        Some("NewShield"),
    );

    let converted = shield(&sim);
    assert_eq!(converted.type_name(), "TestShield");
    assert_eq!(converted.hp(), 40);
    assert!(
        !converted.self_healing_enabled(),
        "the kept old type still gates self-healing by its EnabledBy list"
    );
}

/// A parked shield restored into a different `ShieldType` runs the same
/// `AllowTransfer.Convert` decision as a direct conversion, including the
/// kept type's `SelfHealing.EnabledBy` answer.
#[test]
fn a_parked_shield_follows_convert_rules_when_restored_into_another_type() {
    let rules = conversion_rules("AllowTransfer.Convert=yes\nSelfHealing.EnabledBy=GAPOWR");
    let (mut sim, _) = scene(&rules);
    let state = sim
        .substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap();
    state.fill(40);
    state.allow_self_healing(false);

    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        None,
    );
    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        Some("NewShield"),
    );

    let restored = shield(&sim);
    assert_eq!(restored.type_name(), "TestShield");
    assert_eq!(restored.hp(), 40);
    assert!(!restored.self_healing_enabled());

    let rules = conversion_rules("AllowTransfer.Convert=no");
    let (mut sim, _) = scene(&rules);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);
    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        None,
    );
    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        Some("NewShield"),
    );
    let restored = shield(&sim);
    assert_eq!(restored.type_name(), "NewShield");
    assert_eq!(restored.hp(), 80, "40/100 becomes 80/200");
}

/// A missing destination or an unknown old type returns before consuming the
/// source shield.
#[test]
fn sync_shield_to_another_validates_before_consuming_the_source_shield() {
    let rules = conversion_rules("AllowTransfer=yes");
    let (mut sim, _) = scene(&rules);
    add_conversion_target(&mut sim, 2, "TEST2");
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);

    super::sync_shield_to_another(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame() as i32,
        1,
        99,
        &rules,
    );
    let source = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .seldom
        .shield
        .as_ref()
        .expect("source shield stays intact when the destination is missing");
    assert_eq!(source.type_name(), "TestShield");
    assert_eq!(source.hp(), 40);
    assert!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .shield
            .is_none(),
        "destination keeps no partial shield"
    );

    sim.substrate.entities.get_mut(1).unwrap().seldom.shield = Some(Box::new(ShieldState::new(
        "GoneShield".to_owned(),
        100,
        100,
    )));
    super::sync_shield_to_another(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame() as i32,
        1,
        2,
        &rules,
    );

    let source = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .seldom
        .shield
        .as_ref()
        .expect("source shield stays intact when its old type is unknown");
    assert_eq!(source.type_name(), "GoneShield");
    assert_eq!(source.hp(), 100);
    assert!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .shield
            .is_none(),
        "destination keeps no partial shield"
    );
}

/// A destination with no shield type parks the old shield
/// (`ConvertCheck` case 1), while a transferring shield survives even then.
#[test]
fn a_destination_without_a_shield_removes_a_non_transferring_shield() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n1=PLAIN\n\
         [TEST]\nStrength=200\nArmor=heavy\nShieldType=TestShield\n\
         [PLAIN]\nStrength=200\nArmor=heavy\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nInitialStrength=100\nArmor=none\nAllowTransfer=no\n",
    ))
    .unwrap();
    let (mut sim, _) = scene(&rules);
    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        None,
    );
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .shield
            .is_none()
    );
    let parked = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .seldom
        .saved_shield
        .as_ref()
        .expect("the shield is parked while the type has none");
    assert_eq!(parked.type_name(), "TestShield");
    assert_eq!(parked.hp(), 100);

    let _ = super::convert_shield_for_type_change(
        &mut sim.substrate.entities,
        sim.session.binary_frame() as i32,
        1,
        &rules,
        Some("TestShield"),
    );
    assert_eq!(shield(&sim).type_name(), "TestShield");
    assert_eq!(shield(&sim).hp(), 100);
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .saved_shield
            .is_none()
    );
}

/// Phobos healing target evaluation (`HealthRatio_Wrapper` / AresScheme):
/// a negative-damage weapon treats a full-health unit whose active shield is
/// damaged as healable, unless the warhead penetrates shields.
#[test]
fn negative_damage_fire_error_sees_a_damaged_unpenetrated_shield() {
    use crate::sim::combat::fire_error::FireError;
    use crate::sim::combat::fire_error_world::FireSubject;

    let heal_rules = |warhead_keys: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=MEDV\n1=TANK\n\
             [MEDV]\nStrength=300\nArmor=heavy\nPrimary=Mend\n\
             [TANK]\nStrength=300\nArmor=heavy\nShieldType=TestShield\n\
             [ShieldTypes]\n0=TestShield\n\
             [TestShield]\nStrength=100\nInitialStrength=100\nArmor=none\n\
             [Mend]\nDamage=-50\nROF=30\nRange=6\nWarhead=HealWH\nOmniFire=yes\n\
             [HealWH]\nCellSpread=0\nPercentAtMax=1\n{VERSES}\n{warhead_keys}\n"
        )))
        .expect("heal fixture rules")
    };
    let scene = |rules: &RuleSet| {
        let mut sim = Simulation::with_seed(1);
        let firer = sim
            .spawn_object("MEDV", "Neutral", 10, 10, 0, rules)
            .expect("firer");
        let target = sim
            .spawn_object("TANK", "Neutral", 11, 10, 0, rules)
            .expect("target");
        for id in [firer, target] {
            if let Some((_, mut hot)) = sim.substrate.entities.hot_slot_mut_for_test(id) {
                hot.health_mut().set_for_test(300);
                hot.status_mut()
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(false);
            }
        }
        (sim, firer, target)
    };
    let error = |sim: &Simulation, rules: &RuleSet, firer: u64, target: u64| {
        FireSubject {
            occupancy: &sim.substrate.occupancy,
            entities: &sim.substrate.entities,
            spawn_managers: &sim.substrate.spawn_managers,
            bombs: &sim.bombs,
            voxel_anims: &sim.substrate.voxel_anims,
            interner: &sim.interner,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            alliances: &sim.house_alliances,
            active_wave_links: &sim.active_wave_links,
            houses: &sim.houses,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            power_states: &sim.power_states,
            rules,
            fog: None,
            firer: sim.substrate.entities.get(firer).unwrap(),
            obj: rules.object("MEDV").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(target)),
            weapon_index: 0,
        }
        .fire_error(true)
    };

    let rules = heal_rules("");
    let (mut sim, firer, target) = scene(&rules);
    assert_eq!(
        sim.substrate
            .entities
            .get(target)
            .unwrap()
            .seldom
            .shield
            .as_ref()
            .expect("spawn binds ShieldType")
            .type_name(),
        "TestShield"
    );
    assert_eq!(
        error(&sim, &rules, firer, target),
        FireError::Illegal,
        "a full-health target with a full shield is not a heal target"
    );
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(50);
    assert_ne!(
        error(&sim, &rules, firer, target),
        FireError::Illegal,
        "the damaged shield makes the full-health target healable"
    );
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(0);
    assert_eq!(
        error(&sim, &rules, firer, target),
        FireError::Illegal,
        "a broken shield no longer counts"
    );

    let pen_rules = heal_rules("Shield.Penetrate=yes");
    let (mut sim, firer, target) = scene(&pen_rules);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(50);
    assert_eq!(
        error(&sim, &pen_rules, firer, target),
        FireError::Illegal,
        "Shield.Penetrate skips the shield health check"
    );

    use crate::sim::world::HealArmKeys;
    use crate::sim::world::UnitRepairAction;
    let repair_action = |sim: &Simulation, rules: &RuleSet, actor: u64, target: u64| {
        sim.unit_repair_action(
            actor,
            target,
            sim.interner.get("Neutral").expect("Neutral house"),
            HealArmKeys::default(),
            rules,
        )
    };
    let (mut sim, firer, target) = scene(&rules);
    let neutral = sim.interner.intern("Neutral");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            neutral, 0, None, true, 0, 10,
        ));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(neutral));
    assert_eq!(
        repair_action(&sim, &rules, firer, target),
        None,
        "a full-health, full-shield ally is not a repair target"
    );
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(50);
    assert_eq!(
        repair_action(&sim, &rules, firer, target),
        Some(UnitRepairAction::Repair),
        "a damaged shield makes a full-health ally a repair target"
    );
    let (mut sim, firer, target) = scene(&pen_rules);
    let neutral = sim.interner.intern("Neutral");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            neutral, 0, None, true, 0, 10,
        ));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(neutral));
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(50);
    assert_eq!(
        repair_action(&sim, &pen_rules, firer, target),
        None,
        "Shield.Penetrate repairs by hull health only"
    );
}

/// Phobos `ShieldClass::SyncShieldToAnother` evaluates
/// `AllowTransfer.Get(Attached)` on the receiving shield before copying the
/// source's `Attached`: a fresh receiver defaults to `Attached=false`, so an
/// attached source retypes by default, while an existing attached receiver
/// keeps the source type with the same `AllowTransfer` default.
#[test]
fn sync_shield_to_another_reads_the_receiving_shields_attached_flag() {
    let rules = conversion_rules("");
    let attach_source = |sim: &mut Simulation| {
        let old_ty = rules.shield_type("TestShield").unwrap();
        let mut attached = ShieldState::new_attached(
            "TestShield".to_owned(),
            old_ty.initial_strength(),
            old_ty.strength(),
        );
        attached.fill(40);
        sim.substrate.entities.get_mut(1).unwrap().seldom.shield = Some(Box::new(attached));
    };

    let (mut sim, _) = scene(&rules);
    attach_source(&mut sim);
    add_conversion_target(&mut sim, 2, "TEST2");
    super::sync_shield_to_another(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame() as i32,
        1,
        2,
        &rules,
    );
    let destination = sim
        .substrate
        .entities
        .get(2)
        .unwrap()
        .seldom
        .shield
        .as_ref()
        .expect("the attached source retypes onto a fresh receiver");
    assert_eq!(destination.type_name(), "NewShield");
    assert_eq!(destination.hp(), 80, "40/100 becomes 80/200");
    assert!(
        destination.is_attached(),
        "the converted shield copies the source's Attached afterward"
    );

    let (mut sim, _) = scene(&rules);
    attach_source(&mut sim);
    add_conversion_target(&mut sim, 2, "TEST2");
    let new_ty = rules.shield_type("NewShield").unwrap();
    sim.substrate.entities.get_mut(2).unwrap().seldom.shield =
        Some(Box::new(ShieldState::new_attached(
            "NewShield".to_owned(),
            new_ty.initial_strength(),
            new_ty.strength(),
        )));
    super::sync_shield_to_another(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame() as i32,
        1,
        2,
        &rules,
    );
    let destination = sim
        .substrate
        .entities
        .get(2)
        .unwrap()
        .seldom
        .shield
        .as_ref()
        .expect("an attached receiver keeps the source shield type");
    assert_eq!(destination.type_name(), "TestShield");
    assert_eq!(destination.hp(), 40);
    assert!(destination.is_attached());
}

/// Production conversion path: converting to a type with no `ShieldType=`
/// keeps the original shield parked until a later conversion restores it.
#[test]
fn production_conversion_parks_the_shield_across_a_shieldless_type() {
    let rules = conversion_rules("AllowTransfer=no");
    let (mut sim, _) = scene(&rules);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .shield
        .as_mut()
        .unwrap()
        .fill(40);
    let plain = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: "PLAIN".to_owned(),
    };
    assert!(sim.convert_techno_type(1, &plain, &rules, &mut FrameEffects::default()));
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(entity.seldom.shield.is_none());
    assert_eq!(
        entity.seldom.saved_shield.as_deref().map(ShieldState::hp),
        Some(40)
    );
    let back = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: "TEST".to_owned(),
    };
    assert!(sim.convert_techno_type(1, &back, &rules, &mut FrameEffects::default()));
    assert_eq!(shield(&sim).type_name(), "TestShield");
    assert_eq!(shield(&sim).hp(), 40);
}

/// Phobos `ShieldClass::ResponseAttack` (`ShieldClass.cpp:347-355`) reports a
/// harvester's retained `GetDestination(pUnit)` cell, not its current cell.
#[test]
fn harvester_shield_response_attack_reports_the_retained_destination() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::combat::UnderAttackLine;
    use crate::sim::combat::world_receiver::{ReceiverRun, commit_entities};
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::DriveLocomotionRuntime;
    use crate::sim::movement::locomotor::LocomotorState;

    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=TEST\n\
         [Warheads]\n0=WH\n\
         [TEST]\nStrength=200\nArmor=heavy\nHarvester=yes\nShieldType=TestShield\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nInitialStrength=100\nArmor=none\n\
         [WH]\nCellSpread=0\nPercentAtMax=1\n{VERSES}\n"
    )))
    .expect("harvester shield fixture rules");
    assert!(rules.phobos());
    assert!(rules.object("TEST").unwrap().harvester);

    let mut sim = Simulation::with_seed(1);
    let owner = sim.interner.intern("Neutral");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let type_ref = sim.interner.intern("TEST");
    let mut entity = GameEntity::test_default(1, "TEST", "Neutral", 10, 10);
    entity.set_owner_for_test(owner);
    entity.set_type_ref_for_test(type_ref);
    let shield_type = rules.shield_type("TestShield").expect("fixture type");
    entity.seldom.shield = Some(Box::new(ShieldState::new(
        "TestShield".to_owned(),
        shield_type.initial_strength(),
        shield_type.strength(),
    )));
    let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Drive);
    assert!(locomotor.install_drive_state_for_test(Some(
        DriveLocomotionRuntime::default().with_head_to_for_test(Some(DriveCoord::cell(14, 12, 0)))
    )));
    entity.locomotor = Some(locomotor);
    sim.substrate.entities.insert(entity);
    sim.substrate
        .entities
        .health_mut_for_test(1)
        .unwrap()
        .set_for_test(200);
    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);

    let warhead = sim.interner.intern("WH");
    let mut pings = Vec::new();
    let mut run = ReceiverRun::default();
    commit_entities(
        &mut sim,
        &mut run,
        &[EntityDamageEvent::area(
            1,
            10,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
        )],
        None,
        &rules,
        None,
        &mut pings,
    );
    assert_eq!(pings.len(), 1, "shield-absorbed hit warns the owner once");
    assert!(matches!(pings[0].line, UnderAttackLine::OreMiner));
    assert_eq!(
        (pings[0].rx, pings[0].ry),
        (14, 12),
        "ShieldClass::ResponseAttack uses GetDestination(pUnit), not the current cell (10, 10)"
    );
}

/// `ShieldClass::ResponseAttack` warns only for a human victim house and uses
/// the own building line; native `BuildingUnderAttack` returns early for a
/// 1x1 undeployer and the ally line is skipped by the CurrentPlayer gate.
#[test]
fn shield_response_attack_building_gate_and_1x1_early_return() {
    use crate::sim::combat::UnderAttackLine;
    use crate::sim::combat::world_receiver::{ReceiverRun, commit_entities};

    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n\
         [BuildingTypes]\n0=BLD\n1=BLD1\n\
         [Warheads]\n0=WH\n\
         [BLD]\nStrength=300\nArmor=heavy\nFoundation=2x2\nShieldType=TestShield\n\
         [BLD1]\nStrength=300\nArmor=heavy\nFoundation=1x1\nUndeploysInto=TEST\n\
         ShieldType=TestShield\n\
         [VehicleTypes]\n0=TEST\n\
         [TEST]\nStrength=100\nArmor=heavy\n\
         [ShieldTypes]\n0=TestShield\n\
         [TestShield]\nStrength=100\nInitialStrength=100\nArmor=none\n\
         [WH]\nCellSpread=0\nPercentAtMax=1\n{VERSES}\n"
    )))
    .expect("building shield fixture rules");
    assert!(rules.object("BLD1").unwrap().is_1x1_with_undeploy());

    let mut sim = Simulation::with_seed(1);
    let human_owner = sim.interner.intern("HumanHouse");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            human_owner,
            0,
            None,
            true,
            0,
            10,
        ));
    let ai_owner = sim.interner.intern("AIHouse");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            ai_owner, 0, None, false, 0, 10,
        ));
    let human = sim
        .spawn_object("BLD", "HumanHouse", 4, 4, 0, &rules)
        .unwrap();
    let ai = sim
        .spawn_object("BLD", "AIHouse", 10, 10, 0, &rules)
        .unwrap();
    let small = sim
        .spawn_object("BLD1", "HumanHouse", 20, 20, 0, &rules)
        .unwrap();
    let warhead = sim.interner.intern("WH");

    let mut run = ReceiverRun::default();
    let mut human_pings = Vec::new();
    commit_entities(
        &mut sim,
        &mut run,
        &[EntityDamageEvent::area(
            human,
            10,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
        )],
        None,
        &rules,
        None,
        &mut human_pings,
    );
    assert_eq!(human_pings.len(), 1);
    assert_eq!(human_pings[0].owner, human_owner);
    assert!(matches!(
        human_pings[0].line,
        UnderAttackLine::House { allies: false }
    ));

    let mut run = ReceiverRun::default();
    let mut ai_pings = Vec::new();
    commit_entities(
        &mut sim,
        &mut run,
        &[EntityDamageEvent::area(
            ai,
            10,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
        )],
        None,
        &rules,
        None,
        &mut ai_pings,
    );
    assert!(
        ai_pings.is_empty(),
        "non-human owners cannot be CurrentPlayer"
    );

    let mut run = ReceiverRun::default();
    let mut small_pings = Vec::new();
    commit_entities(
        &mut sim,
        &mut run,
        &[EntityDamageEvent::area(
            small,
            10,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
        )],
        None,
        &rules,
        None,
        &mut small_pings,
    );
    assert!(
        small_pings.is_empty(),
        "BuildingUnderAttack returns for a 1x1 undeployer"
    );
}

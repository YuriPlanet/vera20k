use super::*;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::world::intern_rule_type_ids;

fn effect(duration: i32) -> AttachEffectType {
    let mut effect = AttachEffectType::default();
    effect.duration = duration;
    effect
}

fn cumulative_effect(duration: i32, max_count: i32) -> AttachEffectType {
    let mut effect = effect(duration);
    effect.cumulative = true;
    effect.cumulative_max_count = max_count;
    effect
}

fn attach_with(
    list: &mut AttachEffectList,
    effect: &AttachEffectType,
    override_duration: i32,
) -> AttachOutcome {
    list.attach(
        0,
        AttachEffectParams {
            duration_override: override_duration,
            delay: -1,
            ..AttachEffectParams::default()
        },
        effect,
        AttachPolicy::default(),
        None,
        &[],
        AttachEffectDurationFactors::default(),
    )
}

/// `Animation.HideIfAttachedWith`: a listed type being attached keeps the
/// effect's animation away; when that type expires the next frame
/// recreates it.
#[test]
fn hide_if_attached_with_hides_and_restores_the_animation() {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nAttachEffect.AttachTypes=SHOOTER,HIDER\n\
         AttachEffect.Delays=-1\n\
         [AttachEffectTypes]\n0=SHOOTER\n1=HIDER\n\
         [SHOOTER]\nDuration=100\nAnimation=PULSE\n\
         Animation.HideIfAttachedWith=HIDER\n\
         [HIDER]\nDuration=3\n",
    );
    let art = IniFile::from_str("[PULSE]\nRate=900\nEnd=4\n");
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
        .process_with_fixed_art(&art)
        .expect("rules process");
    let mut rules =
        crate::rules::ruleset::RuleSet::from_processed_rules(&processed).expect("rules");
    let mut registry = ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("PULSE", 4);
    rules.install_art_data(registry);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let target = sim
        .spawn_object("TARGET", "Americans", 20, 20, 0, &rules)
        .expect("spawn");
    let shooter_anim = |sim: &Simulation| {
        sim.entities()
            .get(target)
            .unwrap()
            .phobos_attach_effects()
            .instances()
            .iter()
            .find(|instance| instance.type_index() == 0)
            .and_then(|instance| instance.anim())
    };

    sim.update_phobos_attach_effects(target, &rules);
    assert!(
        shooter_anim(&sim).is_none(),
        "HIDER is attached, so the animation stays hidden"
    );
    sim.update_phobos_attach_effects(target, &rules);
    assert!(shooter_anim(&sim).is_none());
    sim.update_phobos_attach_effects(target, &rules);
    assert!(
        shooter_anim(&sim).is_some(),
        "the expired HIDER no longer hides the animation"
    );
}

/// The list round-trips through serde with its instance state intact.
#[test]
fn the_list_round_trips_through_serde() {
    let effect = cumulative_effect(4, 2);
    let mut list = AttachEffectList::default();
    attach_with(&mut list, &effect, 0);
    list.tick_all(std::slice::from_ref(&effect), &[], |_, _, _| false);
    let json = serde_json::to_string(&list).expect("serialize");
    let back: AttachEffectList = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, list);
}

/// A two-house arena built from the given rules text, with every type id
/// and rule handle interned, ready for production spawns.
fn arena_scene(text: &str, seed: u64) -> (Simulation, crate::rules::ruleset::RuleSet) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(text);
    let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules parse");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    (sim, rules)
}

/// A scene with fixed animation art, for effect animations and cumulative
/// lists whose frame counts the runtime must see.
fn art_scene(
    text: &str,
    art_text: &str,
    frames: &[(&str, i32)],
    seed: u64,
) -> (Simulation, crate::rules::ruleset::RuleSet) {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    let ini = crate::sim::arena_fixture::clear_ground_ini(text);
    let art = IniFile::from_str(art_text);
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
        .process_with_fixed_art(&art)
        .expect("rules process");
    let mut rules =
        crate::rules::ruleset::RuleSet::from_processed_rules(&processed).expect("rules");
    let mut registry = ArtRegistry::from_ini(&art);
    for &(name, count) in frames {
        registry.bind_anim_frame_count_for_test(name, count);
    }
    rules.install_art_data(registry);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    (sim, rules)
}

fn spawn(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    type_name: &str,
    owner: &str,
    rx: u16,
    ry: u16,
) -> u64 {
    sim.spawn_object(type_name, owner, rx, ry, 0, rules)
        .unwrap_or_else(|| panic!("arena spawn {type_name}"))
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.substrate
        .entities
        .health(id)
        .expect("live entity")
        .current()
}

fn attach_count(entities: &EntityStore, id: u64) -> usize {
    entities
        .get(id)
        .expect("live entity")
        .phobos_attach_effects()
        .instances()
        .len()
}

const ALL_HIT: &str = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

/// Phobos `TechnoClass_Limbo_Wrapper`: a removed `DiscardOn=Entry` effect
/// leaves the cached stats and fires its `Discard` expire weapon at the
/// object before the Limbo body.
#[test]
fn limbo_entry_discard_recalculates_and_fires_the_discard_weapon() {
    let (mut sim, rules) = arena_scene(
        &format!(
            "[Countries]\n0=Americans\n[VehicleTypes]\n0=TARGET\n\
             [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
             AttachEffect.AttachTypes=ENTRY\n\
             [HIT]\n{ALL_HIT}\
             [EXPW]\nDamage=5\nRange=1\nWarhead=HIT\n\
             [AttachEffectTypes]\n0=ENTRY\n\
             [ENTRY]\nDuration=-1\nDiscardOn=entry\nFirepowerMultiplier=2\n\
             ExpireWeapon=EXPW\nExpireWeapon.TriggerOn=discard\n"
        ),
        17,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    sim.update_phobos_attach_effects(target, &rules);
    let firepower = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(target)
            .expect("live entity")
            .phobos_stat_multipliers()
            .firepower
    };
    assert_eq!(firepower(&sim), 2.0);
    sim.limbo_phobos_attach_effects(
        target,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::empty(),
    );
    assert_eq!(attach_count(&sim.substrate.entities, target), 0);
    assert_eq!(firepower(&sim), 1.0, "the effect's factor is gone");
    assert_eq!(health(&sim, target), 995, "the discard weapon detonated");
}

/// Phobos `AttachEffect.RequiredTypes` on a weapon: without the effect on
/// the target GetFireError returns `Cant`; with it the same shot is legal.
#[test]
fn a_weapon_attach_effect_requirement_gates_the_fire_error() {
    use crate::sim::combat::fire_error::FireError;

    let build = |attach: bool, weapon_extra: &str| {
        let (sim, rules) = arena_scene(
            &format!(
                "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=ATTACKER\n1=TARGET\n\
                 [ATTACKER]\nStrength=1000\nSpeed=6\nArmor=none\nPrimary=GATEW\n\
                 [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n{}\
                 [HIT]\n{ALL_HIT}\
                 [GATEW]\nDamage=10\nRange=-2\nWarhead=HIT\nOmniFire=yes\n{weapon_extra}\
                 [AttachEffectTypes]\n0=REQ\n1=OTHER\n[REQ]\nDuration=-1\n[OTHER]\nDuration=-1\n",
                if attach {
                    "AttachEffect.AttachTypes=REQ\n"
                } else {
                    ""
                }
            ),
            41,
        );
        (sim, rules)
    };
    let run = |attach: bool, weapon_extra: &str| {
        let (mut sim, rules) = build(attach, weapon_extra);
        let attacker = spawn(&mut sim, &rules, "ATTACKER", "Russians", 20, 20);
        let victim = spawn(&mut sim, &rules, "TARGET", "Americans", 23, 20);
        if attach {
            sim.update_phobos_attach_effects(victim, &rules);
        }
        crate::sim::combat::fire_error_world::FireSubject {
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
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(attacker).unwrap(),
            obj: rules.object("ATTACKER").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(victim)),
            weapon_index: 0,
        }
        .fire_error(false)
    };

    assert_eq!(
        run(false, "AttachEffect.RequiredTypes=REQ\n"),
        FireError::Cant,
        "the target lacks REQ"
    );
    assert_eq!(
        run(true, "AttachEffect.RequiredTypes=REQ\n"),
        FireError::Ok,
        "the target carries REQ, so the shot is legal"
    );

    // `Required.Any` needs only one listed entry; the default needs all.
    assert_eq!(
        run(
            true,
            "AttachEffect.RequiredTypes=REQ,OTHER\nAttachEffect.Required.Any=yes\n"
        ),
        FireError::Ok,
        "one of the two required entries is present"
    );
    assert_eq!(
        run(true, "AttachEffect.RequiredTypes=REQ,OTHER\n"),
        FireError::Cant,
        "the default needs every required entry"
    );

    // `Disallowed.Any` defaults true; clearing it needs every entry.
    assert_eq!(
        run(true, "AttachEffect.DisallowedTypes=REQ,OTHER\n"),
        FireError::Cant,
        "any disallowed entry refuses the shot"
    );
    assert_eq!(
        run(
            true,
            "AttachEffect.DisallowedTypes=REQ,OTHER\nAttachEffect.Disallowed.Any=no\n"
        ),
        FireError::Ok,
        "requireAll disallowed needs the whole list"
    );

    // A self-owned effect does not come from the shot's source.
    assert_eq!(
        run(
            true,
            "AttachEffect.RequiredTypes=REQ\nAttachEffect.SameSourceOnly=yes\n"
        ),
        FireError::Cant,
        "the target's own effect is not from the firer"
    );
    // The instance's house is the target's own house for a self effect.
    assert_eq!(
        run(
            true,
            "AttachEffect.RequiredTypes=REQ\nAttachEffect.Required.Houses=enemies\n"
        ),
        FireError::Ok,
        "the target's house is the firer's enemy"
    );
    assert_eq!(
        run(
            true,
            "AttachEffect.RequiredTypes=REQ\nAttachEffect.Required.Houses=owner\n"
        ),
        FireError::Cant,
        "the target's house is not the firer's"
    );
}

/// Phobos `AttachEffect.CumulativeRemoveMinCounts` / `MaxCounts` and
/// `RemoveGroups`: the min keeps the whole stack, the max removes only
/// that many, a later pass below the min keeps the rest, and a group
/// removes what is left.
#[test]
fn warhead_removal_boundaries_follow_min_max_counts_and_groups() {
    let (mut sim, rules) = arena_scene(
        &format!(
            "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
             [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
             AttachEffect.AttachTypes=STACK,STACK,STACK\nAttachEffect.Delays=-1\n\
             [Warheads]\n0=KEEPMIN\n1=LIMITMAX\n2=LATERMIN\n3=GROUPOFF\n\
             [KEEPMIN]\n{ALL_HIT}AttachEffect.RemoveTypes=STACK\n\
             AttachEffect.CumulativeRemoveMinCounts=4\n\
             [LIMITMAX]\n{ALL_HIT}AttachEffect.RemoveTypes=STACK\n\
             AttachEffect.CumulativeRemoveMaxCounts=2\n\
             [LATERMIN]\n{ALL_HIT}AttachEffect.RemoveTypes=STACK\n\
             AttachEffect.CumulativeRemoveMinCounts=3\n\
             [GROUPOFF]\n{ALL_HIT}AttachEffect.RemoveGroups=tag\n\
             [AttachEffectTypes]\n0=STACK\n\
             [STACK]\nDuration=100\nCumulative=yes\nGroups=tag\n"
        ),
        43,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    sim.update_phobos_attach_effects(target, &rules);
    assert_eq!(
        attach_count(&sim.substrate.entities, target),
        3,
        "three stacked instances"
    );

    let detonate = |sim: &mut Simulation, warhead: &str| {
        let warhead_ref = sim.interner.intern(warhead);
        let impact = {
            let (entity, status) = sim.substrate.entities.get_with_status(target).unwrap();
            crate::sim::movement::ground_pose::object_get_coords(
                entity,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            )
        };
        let detonation = crate::sim::projectile::ProjectileDetonation {
            projectile_id: u64::MAX,
            source_id: target,
            target: crate::sim::projectile::ProjectileTarget::Entity(target),
            impact: crate::sim::projectile::ProjectileCoord::new(impact.x, impact.y, impact.z),
            payload: crate::sim::projectile::ProjectilePayload::new(1, warhead_ref, None, false),
            reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
        };
        sim.commit_projectile_detonations(
            &rules,
            None,
            &[detonation],
            &mut crate::sim::world::FrameEffects::empty(),
        );
    };

    detonate(&mut sim, "KEEPMIN");
    assert_eq!(
        attach_count(&sim.substrate.entities, target),
        3,
        "min 4 keeps the stack of 3"
    );

    detonate(&mut sim, "LIMITMAX");
    assert_eq!(
        attach_count(&sim.substrate.entities, target),
        1,
        "max 2 removed two"
    );

    detonate(&mut sim, "LATERMIN");
    assert_eq!(
        attach_count(&sim.substrate.entities, target),
        1,
        "min 3 keeps the last one"
    );

    detonate(&mut sim, "GROUPOFF");
    assert_eq!(
        attach_count(&sim.substrate.entities, target),
        0,
        "the group removed the last"
    );
}

/// Phobos `ExpireWeapon.TriggerOn=remove`: the weapon fires when a
/// warhead's `AttachEffect.RemoveTypes` takes the effect off its owner.
#[test]
fn a_removed_effect_fires_its_remove_weapon() {
    let (mut sim, rules) = arena_scene(
        &format!(
            "[Countries]\n0=Americans\n[VehicleTypes]\n0=TARGET\n\
             [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
             AttachEffect.AttachTypes=REMOVABLE\nAttachEffect.Delays=-1\n\
             [Warheads]\n0=REMWH\n\
             [REMWH]\n{ALL_HIT}AttachEffect.RemoveTypes=REMOVABLE\n\
             [HIT]\n{ALL_HIT}\
             [EXPW]\nDamage=5\nRange=1\nWarhead=HIT\n\
             [AttachEffectTypes]\n0=REMOVABLE\n\
             [REMOVABLE]\nDuration=100\nExpireWeapon=EXPW\n\
             ExpireWeapon.TriggerOn=remove\n"
        ),
        47,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    sim.update_phobos_attach_effects(target, &rules);
    assert_eq!(attach_count(&sim.substrate.entities, target), 1);

    let warhead_ref = sim.interner.intern("REMWH");
    let impact = {
        let (entity, status) = sim.substrate.entities.get_with_status(target).unwrap();
        crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: u64::MAX,
        source_id: target,
        target: crate::sim::projectile::ProjectileTarget::Entity(target),
        impact: crate::sim::projectile::ProjectileCoord::new(impact.x, impact.y, impact.z),
        payload: crate::sim::projectile::ProjectilePayload::new(1, warhead_ref, None, false),
        reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
    };
    sim.commit_projectile_detonations(
        &rules,
        None,
        &[detonation],
        &mut crate::sim::world::FrameEffects::empty(),
    );
    assert_eq!(
        attach_count(&sim.substrate.entities, target),
        0,
        "the warhead removed it"
    );
    assert_eq!(
        health(&sim, target),
        994,
        "the remove weapon fired for 5 on top of the warhead's 1"
    );
}

/// A positive re-creation delay clears the duration and arms the delay.
#[test]
fn reset_arms_the_recreation_delay() {
    let effect = effect(4);
    let mut instance = AttachEffectInstance::new(
        0,
        AttachEffectParams {
            recreation_delay: 3,
            ..AttachEffectParams::default()
        },
        &effect,
        AttachEffectDurationFactors::default(),
        None,
    );
    assert!(instance.reset_if_recreatable());
    assert_eq!(instance.remaining(), 0);
    assert_eq!(instance.current_delay(), 3);
    assert!(instance.should_refresh(), "the queued refresh refills it");
}

/// `TechnoExt::GetCurrentArmorMultiplier`: the duration factor is the unit
/// armor times the owner country's category armor, the AttachEffect product
/// and the STRONGER rank stage.
#[test]
fn duration_armor_folds_country_attach_effect_and_rank() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n\
         [VehicleTypes]\n0=TARGET\n\
         [Americans]\nArmorUnitsMult=2.0\n\
         [General]\nVeteranArmor=0.25\n\
         [AttachEffectTypes]\n0=ARMOR\n\
         [ARMOR]\nDuration=-1\nArmorMultiplier=0.5\n\
         [TARGET]\nStrength=100\nArmor=none\nSpeed=6\nVeteranAbilities=STRONGER\n\
         AttachEffect.AttachTypes=ARMOR\n",
        0x51_AA_17,
    );
    let target = sim
        .spawn_object("TARGET", "Americans", 20, 20, 0, &rules)
        .expect("target");
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .veterancy
        .set_rank_for_test(100);
    sim.update_phobos_attach_effects(target, &rules);
    let factors = attach_effect_duration_factors(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        target,
        None,
        &rules,
    );
    assert_eq!(factors.armor, 0.25, "2.0 country * 0.25 rank * 0.5 AE");
}

/// `TechnoExt::GetCurrentFirepowerMultiplier` folds the transport's
/// `OpenTopped.DamageMultiplier` and the passenger's
/// `OpenTransport.DamageMultiplier`, each over its global.
#[test]
fn duration_firepower_folds_open_topped_type_multipliers() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n\
         [VehicleTypes]\n0=BFRT\n1=E1\n\
         [Americans]\n\
         [CombatDamage]\nOpenToppedDamageMultiplier=0.5\nOpenTransport.DamageMultiplier=0.5\n\
         [BFRT]\nStrength=600\nArmor=heavy\nSpeed=4\nPassengers=1\nSizeLimit=2\n\
         OpenTopped=yes\nOpenTopped.DamageMultiplier=2.0\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [E1]\nStrength=125\nArmor=none\nSpeed=4\nSize=1\n\
         OpenTransport.DamageMultiplier=4.0\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
        0x51_AA_18,
    );
    let transport = sim
        .spawn_object("BFRT", "Americans", 20, 20, 0, &rules)
        .expect("transport");
    let passenger = sim
        .spawn_object("E1", "Americans", 21, 20, 0, &rules)
        .expect("passenger");
    sim.substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::boarded_for_test(
            transport, true,
        ));
    let factors = attach_effect_duration_factors(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        passenger,
        Some(passenger),
        &rules,
    );
    assert_eq!(
        factors.firepower, 8.0,
        "2.0 transport * 4.0 own; the arena's house bias stays 1"
    );
}

/// The bunker branch uses the bunker building type's
/// `BunkerDamageMultiplier` over the global.
#[test]
fn duration_firepower_folds_the_bunker_type_multiplier() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n\
         [VehicleTypes]\n0=TANK\n\
         [BuildingTypes]\n0=BUNKER\n\
         [CombatDamage]\nBunkerDamageMultiplier=0.5\n\
         [BUNKER]\nStrength=1000\nBunker=yes\nBunkerDamageMultiplier=2.0\n\
         [TANK]\nStrength=300\nArmor=heavy\nSpeed=6\nBunkerable=yes\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        0x51_AA_19,
    );
    let bunker = sim
        .spawn_object("BUNKER", "Americans", 20, 20, 0, &rules)
        .expect("bunker");
    let tank = sim
        .spawn_object("TANK", "Americans", 22, 20, 0, &rules)
        .expect("tank");
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(
            bunker,
        ));
    let firepower = crate::sim::combat::crit::current_firepower_multiplier(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        sim.substrate.entities.get(tank).unwrap(),
    );
    assert_eq!(firepower, 2.0, "the bunker type's 2.0 over the global 0.5");
}

/// An occupiable building's own `OccupyDamageMultiplier` replaces the global.
#[test]
fn duration_firepower_folds_the_building_occupy_multiplier() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n\
         [BuildingTypes]\n0=BARRACKS\n\
         [CombatDamage]\nOccupyDamageMultiplier=0.5\n\
         [BARRACKS]\nStrength=1000\nCanBeOccupied=yes\nCanOccupyFire=yes\n\
         MaxNumberOccupants=5\nOccupyDamageMultiplier=4.0\n",
        0x51_AA_1A,
    );
    let building = sim
        .spawn_object("BARRACKS", "Americans", 20, 20, 0, &rules)
        .expect("building");
    let firepower = crate::sim::combat::crit::current_firepower_multiplier(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        sim.substrate.entities.get(building).unwrap(),
    );
    assert_eq!(
        firepower, 4.0,
        "the building type's 4.0 over the global 0.5"
    );
}

/// `[General] Phobos=no` keeps the Phobos firepower stages out even when the
/// type and global keys are present.
#[test]
fn master_switch_off_keeps_the_phobos_firepower_stages_out() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n\
         [BuildingTypes]\n0=BARRACKS\n\
         [General]\nPhobos=no\n\
         [CombatDamage]\nOccupyDamageMultiplier=0.5\n\
         [BARRACKS]\nStrength=1000\nCanBeOccupied=yes\nCanOccupyFire=yes\n\
         MaxNumberOccupants=5\nOccupyDamageMultiplier=4.0\n",
        0x51_AA_1B,
    );
    let building = sim
        .spawn_object("BARRACKS", "Americans", 20, 20, 0, &rules)
        .expect("building");
    assert!(!rules.phobos());
    let firepower = crate::sim::combat::crit::current_firepower_multiplier(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        sim.substrate.entities.get(building).unwrap(),
    );
    assert_eq!(firepower, 1.0, "the master switch keeps the 4.0 stage out");
}

/// `OccupyDamageMultiplier` and `BunkerDamageMultiplier` belong to
/// `BuildingTypeExt`; a VehicleType's same-named keys must not become Phobos
/// keys or leave a building-only value behind.
#[test]
fn building_only_damage_keys_on_a_vehicle_do_not_open_phobos() {
    let (_, rules) = arena_scene(
        "[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=100\nArmor=none\nSpeed=6\n\
         OccupyDamageMultiplier=2.0\nBunkerDamageMultiplier=3.0\n",
        0x51_AA_1D,
    );
    assert!(!rules.phobos(), "the building-only keys stay out");
    let target = rules
        .object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, "TARGET")
        .expect("vehicle type");
    assert_eq!(target.occupy_damage_multiplier(), None);
    assert_eq!(target.bunker_damage_multiplier(), None);
}

/// `[CombatDamage] OpenTransport.DamageMultiplier` is a Phobos key and enters
/// the simulation digest.
#[test]
fn open_transport_global_turns_phobos_on_and_enters_the_digest() {
    let (_, mut rules) = arena_scene(
        "[Countries]\n0=Americans\n\
         [CombatDamage]\nOpenTransport.DamageMultiplier=0.5\n",
        0x51_AA_1C,
    );
    assert!(rules.phobos(), "the global is a Phobos-only key");
    let hash = rules.simulation_config_hash();
    rules.garrison_rules.open_transport_damage_multiplier = 2.0;
    assert_ne!(rules.simulation_config_hash(), hash);
}

/// `GetCritChance`'s AttachEffect fold: a multiplier scales the warhead's
/// chance, extra chances add after it, and the Allow/Disallow lists gate
/// the effect's contribution.
#[test]
fn attach_effect_crit_modifiers_fold_into_the_warhead_chance() {
    use crate::rules::ini_parser::IniFile;
    let crit_damage = |firer_ini: &str, effect_ini: &str| {
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=FIRER\n1=TARGET\n\
             [WeaponTypes]\n0=GUN\n[GUN]\nDamage=0\nRange=5\nROF=20\nWarhead=WH\n\
             [Warheads]\n0=WH\n\
             [WH]\nCellSpread=0\nCrit.Chance=0.05\nCrit.ExtraDamage=50\n\
             [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n{firer_ini}\
             [TARGET]\nStrength=500\nArmor=none\nSpeed=6\n\
             [AttachEffectTypes]\n0=CRIT\n\
             [CRIT]\nDuration=100\n{effect_ini}"
        )))
        .expect("rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let firer = sim
            .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
            .expect("firer");
        let target = sim
            .spawn_object("TARGET", "Russians", 22, 20, 0, &rules)
            .expect("target");
        sim.update_phobos_attach_effects(firer, &rules);
        // The shot's shared dice must miss the bare 0.05 chance, so only a
        // folded chance can crit.
        let mut probe = sim.scenario_rng.clone();
        let dice = probe.random_double();
        assert!(dice > 0.05, "the seed's dice must miss the base chance");
        let coords = {
            let (target, status) = sim.entities().get_with_status(target).expect("target");
            crate::sim::movement::ground_pose::object_get_coords(
                target,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            )
        };
        let detonation = crate::sim::projectile::ProjectileDetonation {
            projectile_id: target,
            source_id: firer,
            target: crate::sim::projectile::ProjectileTarget::Entity(target),
            impact: crate::sim::projectile::ProjectileCoord::new(coords.x, coords.y, coords.z),
            payload: crate::sim::projectile::ProjectilePayload::new(
                0,
                sim.interner.intern("WH"),
                None,
                false,
            ),
            reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
        };
        let mut run = crate::sim::combat::world_receiver::ReceiverRun::default();
        crate::sim::combat::world_receiver::commit_projectiles(
            &mut sim,
            &mut run,
            &[detonation],
            &rules,
            None,
        );
        run.finish();
        500 - sim.entities().health(target).unwrap().current()
    };

    assert_eq!(crit_damage("", ""), 0, "no effect keeps the base chance");
    assert_eq!(
        crit_damage("AttachEffect.AttachTypes=CRIT\n", "Crit.ExtraChance=1.0\n"),
        50,
        "ExtraChance adds after the multiplier"
    );
    assert_eq!(
        crit_damage("AttachEffect.AttachTypes=CRIT\n", "Crit.Multiplier=30\n"),
        50,
        "a multiplier scales the chance"
    );
    assert_eq!(
        crit_damage(
            "AttachEffect.AttachTypes=CRIT\n",
            "Crit.ExtraChance=1.0\nCrit.AllowWarheads=OTHER\n",
        ),
        0,
        "an unmatched AllowWarheads list skips the effect"
    );
    assert_eq!(
        crit_damage(
            "AttachEffect.AttachTypes=CRIT\n",
            "Crit.ExtraChance=1.0\nCrit.DisallowWarheads=wh\n",
        ),
        0,
        "a matching DisallowWarheads list skips the effect"
    );
}
/// The runtime switch, not the build, decides whether a game has effects:
/// `[AttachEffectTypes]` turns Phobos on by itself, and a game that turns it
/// off attaches nothing.
#[test]
fn the_runtime_switch_keeps_stock_games_free_of_effects() {
    use crate::rules::object_type::ObjectCategory;
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nAttachEffect.AttachTypes=BUFF\n\
         [AttachEffectTypes]\n0=BUFF\n[BUFF]\nDuration=10\n",
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
        .process()
        .expect("rules process");
    let mut rules =
        crate::rules::ruleset::RuleSet::from_processed_rules(&processed).expect("rules");
    assert!(
        rules.phobos(),
        "a Phobos-only AttachEffect key turns the switch on"
    );
    let object = rules.object("TARGET").expect("TARGET").clone();
    let mut list = AttachEffectList::default();
    rules.set_phobos_for_test(false);
    assert_eq!(
        attach_initial_effects(
            &mut list,
            ObjectCategory::Vehicle,
            None,
            &object,
            &rules,
            0,
            None,
            &[],
            AttachEffectDurationFactors::default(),
        )
        .attached,
        0
    );
    assert!(list.is_empty());
    rules.set_phobos_for_test(true);
    assert_eq!(
        attach_initial_effects(
            &mut list,
            ObjectCategory::Vehicle,
            None,
            &object,
            &rules,
            0,
            None,
            &[],
            AttachEffectDurationFactors::default(),
        )
        .attached,
        1
    );
    assert_eq!(list.instances().len(), 1);
}

/// Creation attaches both the type's and the owner country's lists; the
/// first AI pass folds their active entries into the stat cache, and a load
/// rebuilds the skipped cache from the restored lists.
#[test]
fn creation_attaches_the_country_list_and_recalculates_the_stat_cache() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n\
         [VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nAttachEffect.AttachTypes=FAST\n\
         [Americans]\nAttachEffect.AttachTypes=COUNTRY\n\
         [AttachEffectTypes]\n0=FAST\n1=COUNTRY\n\
         [FAST]\nDuration=20\nSpeedMultiplier=2.0\n\
         [COUNTRY]\nDuration=20\nArmorMultiplier=0.5\n",
        0,
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .get_mut(&owner)
        .expect("arena house")
        .set_country_for_test(Some(owner));
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    let instances = sim
        .entities()
        .get(target)
        .expect("spawned target")
        .phobos_attach_effects()
        .instances();
    assert_eq!(instances.len(), 2, "type and country lists both attach");
    sim.update_phobos_attach_effects(target, &rules);
    let entity = sim.entities().get(target).expect("updated target");
    assert_eq!(
        entity.phobos_speed_multiplier(),
        2.0,
        "the stat cache folds the type list"
    );
    assert_eq!(
        entity.phobos_armor_multiplier(),
        0.5,
        "the stat cache folds the country list"
    );
    let entity = sim.substrate.entities.remove(target).expect("live target");
    let bytes = crate::util::save_codec::serialize(&entity).expect("serialize entity");
    let restored_entity: crate::sim::game_entity::GameEntity =
        crate::util::save_codec::deserialize(&bytes).expect("deserialize entity");
    assert_eq!(
        restored_entity.phobos_speed_multiplier(),
        1.0,
        "the derived stat cache is skipped by the entity codec"
    );
    let target = sim.substrate.entities.insert(restored_entity);
    sim.rebuild_phobos_stat_multipliers(&rules);
    assert_eq!(
        sim.entities()
            .get(target)
            .expect("restored target")
            .phobos_speed_multiplier(),
        2.0,
        "a load rebuilds the skipped stat cache"
    );
}

/// A country's `AttachOnOwnerChange` list follows the new owner, and the
/// cache is folded after the owner-change mutation.
#[test]
fn owner_change_attaches_the_new_countrys_list() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\n\
         [Americans]\nAttachEffect.AttachTypes=COUNTRY_A\n\
         [Russians]\nAttachEffect.AttachTypes=COUNTRY_B\n\
         AttachEffect.AttachOnOwnerChange=yes\n\
         [AttachEffectTypes]\n0=COUNTRY_A\n1=COUNTRY_B\n\
         [COUNTRY_A]\nDuration=20\nSpeedMultiplier=2.0\n\
         [COUNTRY_B]\nDuration=20\nArmorMultiplier=0.5\n",
        0,
    );
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&americans)
        .expect("arena house")
        .set_country_for_test(Some(americans));
    sim.houses
        .get_mut(&russians)
        .expect("arena house")
        .set_country_for_test(Some(russians));
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    let before = sim
        .entities()
        .get(target)
        .expect("spawned target")
        .phobos_attach_effects()
        .instances();
    assert_eq!(before.len(), 1, "the creation list is the old country's");

    sim.substrate
        .entities
        .get_mut(target)
        .expect("target")
        .set_owner_for_test(russians);
    phobos_attach_effects_on_owner_change(
        &mut sim.substrate.entities,
        &sim.session,
        &sim.interner,
        &sim.houses,
        target,
        americans,
        russians,
        &rules,
    );

    let after = sim
        .entities()
        .get(target)
        .expect("re-owned target")
        .phobos_attach_effects()
        .instances();
    assert_eq!(after.len(), 2, "the new country's list is attached");
    sim.update_phobos_attach_effects(target, &rules);
    assert_eq!(
        sim.entities()
            .get(target)
            .expect("re-owned target")
            .phobos_armor_multiplier(),
        0.5,
        "the first pass after the owner change folds the new list into the cache"
    );
}

/// A boarded rider's GetFireError against a live target, using the
/// production fact reader.
fn fire_error_for(
    sim: &Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    firer: u64,
    firer_type: &str,
    target: u64,
) -> crate::sim::combat::fire_error::FireError {
    crate::sim::combat::fire_error_world::FireSubject {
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
        firer: sim.substrate.entities.get(firer).expect("firer"),
        obj: rules.object(firer_type).expect("firer type"),
        target: Some(crate::sim::combat::TargetKind::Entity(target)),
        weapon_index: 0,
    }
    .fire_error(false)
}

/// Phobos `WeaponTypeExt::AttachEffects`: a weapon hit attaches its own
/// `AttachEffect.AttachTypes` list and applies `DurationOverrides` and
/// `InitialDelays`.
#[test]
fn a_weapon_hit_attaches_its_own_effect_list() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=ATTACKER\n1=TARGET\n\
         [ATTACKER]\nStrength=1000\nSpeed=6\nArmor=none\nPrimary=W\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [HIT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [W]\nDamage=10\nRange=5\nWarhead=HIT\nOmniFire=yes\n\
         AttachEffect.AttachTypes=BUFF,SLOW\n\
         AttachEffect.DurationOverrides=20\n\
         AttachEffect.InitialDelays=2\n\
         [AttachEffectTypes]\n0=BUFF\n1=SLOW\n\
         [BUFF]\nDuration=5\n[SLOW]\nDuration=-1\n",
        43,
    );
    let attacker = spawn(&mut sim, &rules, "ATTACKER", "Russians", 20, 20);
    let victim = spawn(&mut sim, &rules, "TARGET", "Americans", 22, 20);
    let warhead_ref = sim.interner.intern("HIT");
    let weapon = rules.weapon("W").expect("weapon");
    let owner = sim
        .substrate
        .entities
        .get(attacker)
        .expect("attacker")
        .owner();
    let _ = crate::sim::attach_effect::apply_weapon_attach_effects(
        victim,
        weapon,
        Some(attacker),
        Some(owner),
        Some(warhead_ref),
        &rules,
        &mut crate::sim::attach_effect::AttachEffectAnimOwners {
            object_placement_scope_depth: sim.object_placement_scope_depth(),
            substrate: &mut sim.substrate,
            interner: &mut sim.interner,
            building_upgrade_art_names: &sim.building_upgrade_art_names,
            terrain_objects: &mut sim.terrain_objects,
            ore_growth_config: &sim.ore_growth_config,
            ore_growth_state: &mut sim.ore_growth_state,
            houses: &sim.houses,
            session: &sim.session,
            rng: &mut sim.scenario_rng,
            native_unique_ids: &mut sim.native_unique_ids,
            fog: &mut sim.fog,
            lifecycle_test_events: &mut sim.lifecycle_test_events,
            sounds: &mut sim.sound_events,
            projectiles: &mut sim.projectiles,
            waves: &mut sim.waves,
            expiry_listeners: &mut sim.expiry_listeners,
            resolved_terrain: &mut sim.map.resolved_terrain,
            shared_cell_dummy: &sim.map.shared_cell_dummy,
            overlay_grid: &mut sim.map.overlay_grid,
            smudge_grid_slot: &mut sim.map.smudge_grid,
            dirty_cells: &mut sim.dirty_cells,
            power_states: &sim.power_states,
            alpha_shapes: &mut sim.alpha_shapes,
        },
    );

    let instances = sim
        .entities()
        .get(victim)
        .expect("victim")
        .phobos_attach_effects()
        .instances();
    assert_eq!(instances.len(), 2, "both weapon entries reached the target");
    assert_eq!(instances[0].initial_delay(), 2, "InitialDelays applies");
    assert_eq!(
        instances[0].remaining() - instances[0].current_delay(),
        20,
        "DurationOverrides wins over BUFF's own duration"
    );
}

/// Apply `warhead`'s attach list to `target`, as its detonation does.
fn attach_by_warhead(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    target: u64,
    warhead: crate::sim::intern::InternedId,
) {
    let detonations = crate::sim::attach_effect::apply_warhead_attach_effects(
        target,
        warhead,
        None,
        None,
        rules,
        &mut crate::sim::attach_effect::AttachEffectAnimOwners {
            object_placement_scope_depth: sim.object_placement_scope_depth(),
            substrate: &mut sim.substrate,
            interner: &mut sim.interner,
            building_upgrade_art_names: &sim.building_upgrade_art_names,
            terrain_objects: &mut sim.terrain_objects,
            ore_growth_config: &sim.ore_growth_config,
            ore_growth_state: &mut sim.ore_growth_state,
            houses: &sim.houses,
            session: &sim.session,
            rng: &mut sim.scenario_rng,
            native_unique_ids: &mut sim.native_unique_ids,
            fog: &mut sim.fog,
            lifecycle_test_events: &mut sim.lifecycle_test_events,
            sounds: &mut sim.sound_events,
            projectiles: &mut sim.projectiles,
            waves: &mut sim.waves,
            expiry_listeners: &mut sim.expiry_listeners,
            resolved_terrain: &mut sim.map.resolved_terrain,
            shared_cell_dummy: &sim.map.shared_cell_dummy,
            overlay_grid: &mut sim.map.overlay_grid,
            smudge_grid_slot: &mut sim.map.smudge_grid,
            dirty_cells: &mut sim.dirty_cells,
            power_states: &sim.power_states,
            alpha_shapes: &mut sim.alpha_shapes,
        },
    );
    let effects = &mut crate::sim::world::FrameEffects::empty();
    sim.commit_projectile_detonations(rules, None, &detonations, effects);
}

/// Phobos `AEAttachInfoTypeClass::GetAttachParams(index, false)` still applies
/// a warhead's `AttachEffect.InitialDelays`; only `Delays` and
/// `RecreationDelays` are skipped.
#[test]
fn a_warhead_initial_delay_reaches_the_instance() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [Warheads]\n0=HIT\n\
         [HIT]\n\
         AttachEffect.AttachTypes=BUFF\nAttachEffect.InitialDelays=4\n\
         [AttachEffectTypes]\n0=BUFF\n[BUFF]\nDuration=10\n",
        44,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    let warhead_ref = sim.interner.intern("HIT");
    attach_by_warhead(&mut sim, &rules, target, warhead_ref);
    let instance = &sim
        .entities()
        .get(target)
        .expect("target")
        .phobos_attach_effects()
        .instances()[0];
    assert_eq!(instance.initial_delay(), 4);
}

/// Phobos `TechnoClass_GetFireError_DisableWeapons` (`0x6FC0C5`): an active
/// AttachEffect with `DisableWeapons=yes` answers Rearm.
#[test]
fn an_attach_effect_disable_weapons_returns_rearm() {
    use crate::sim::combat::fire_error::FireError;

    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=ATTACKER\n1=TARGET\n\
         [ATTACKER]\nStrength=1000\nSpeed=6\nArmor=none\nPrimary=GUN\n\
         AttachEffect.AttachTypes=DISA\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [HIT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [GUN]\nDamage=10\nRange=5\nWarhead=HIT\nOmniFire=yes\n\
         [AttachEffectTypes]\n0=DISA\n[DISA]\nDuration=-1\nDisableWeapons=yes\n",
        45,
    );
    let attacker = spawn(&mut sim, &rules, "ATTACKER", "Russians", 20, 20);
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 22, 20);
    assert_eq!(
        fire_error_for(&sim, &rules, attacker, "ATTACKER", target),
        FireError::Ok
    );
    sim.update_phobos_attach_effects(attacker, &rules);
    assert_eq!(
        fire_error_for(&sim, &rules, attacker, "ATTACKER", target),
        FireError::Rearm
    );
}

#[test]
fn only_a_boarded_rider_inherits_open_topped_range_modifiers() {
    use crate::sim::passenger::PassengerRole;
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=RIDER\n1=TRANSPORT\n\
         [RIDER]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [TRANSPORT]\nStrength=1000\nSpeed=6\nArmor=none\nOpenTopped=yes\n\
         OpenTopped.UseTransportRangeModifiers=yes\n",
        3838,
    );
    let rider = spawn(&mut sim, &rules, "RIDER", "Russians", 20, 20);
    let carrier = spawn(&mut sim, &rules, "TRANSPORT", "Russians", 21, 20);
    // Aircraft unload can clear the seat before the boarding link.
    let mut unloaded = PassengerRole::boarded_for_test(carrier, true);
    unloaded.clear_carrier_relation();
    for (role, expected) in [
        (PassengerRole::inside_for_test(carrier, false), rider),
        (PassengerRole::boarded_for_test(carrier, true), carrier),
        (unloaded, carrier),
        (PassengerRole::default(), rider),
    ] {
        sim.substrate
            .entities
            .get_mut(rider)
            .unwrap()
            .set_passenger_role_for_test(role);
        assert_eq!(
            range_modifier_source(
                sim.substrate.entities.get(rider).unwrap(),
                Some(&sim.substrate.entities),
                &rules,
                &sim.interner,
            )
            .stable_id(),
            expected,
        );
    }
}

/// Phobos `OpenTopped.CheckTransportDisableWeapons`: a passenger in an
/// open-topped transport cannot fire while the transport's `DisableWeapons`
/// effect is active; the refusal is OutOfRange after T32/T33 pass and before
/// T34's target checks.
#[test]
fn an_open_topped_transport_weapons_disable_returns_out_of_range() {
    use crate::sim::combat::fire_error::FireError;

    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=RIDER\n1=TRANSPORT\n2=TARGET\n\
         [RIDER]\nStrength=1000\nSpeed=6\nArmor=none\nPrimary=GUN\n\
         [TRANSPORT]\nStrength=1000\nSpeed=6\nArmor=none\nOpenTopped=yes\n\
         OpenTopped.CheckTransportDisableWeapons=yes\n\
         AttachEffect.AttachTypes=DISA\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [HIT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [GUN]\nDamage=10\nRange=5\nWarhead=HIT\nOmniFire=yes\nFireInTransport=yes\n\
         [AttachEffectTypes]\n0=DISA\n[DISA]\nDuration=-1\nDisableWeapons=yes\n",
        46,
    );
    let rider = spawn(&mut sim, &rules, "RIDER", "Russians", 20, 20);
    let transport = spawn(&mut sim, &rules, "TRANSPORT", "Russians", 21, 20);
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 24, 20);
    sim.substrate
        .entities
        .get_mut(rider)
        .expect("rider")
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::boarded_for_test(
            transport, true,
        ));
    assert_eq!(
        fire_error_for(&sim, &rules, rider, "RIDER", target),
        FireError::Ok
    );
    sim.update_phobos_attach_effects(transport, &rules);
    assert_eq!(
        fire_error_for(&sim, &rules, rider, "RIDER", target),
        FireError::Range
    );
}

/// The same check from the `[General]` fallback when the transport type sets
/// no `OpenTopped.CheckTransportDisableWeapons` of its own.
#[test]
fn an_open_topped_general_check_rejects_passenger_fire() {
    use crate::sim::combat::fire_error::FireError;

    let (mut sim, rules) = arena_scene(
        "[General]\nOpenTopped.CheckTransportDisableWeapons=yes\n\
         [Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=RIDER\n1=TRANSPORT\n2=TARGET\n\
         [RIDER]\nStrength=1000\nSpeed=6\nArmor=none\nPrimary=GUN\n\
         [TRANSPORT]\nStrength=1000\nSpeed=6\nArmor=none\nOpenTopped=yes\n\
         AttachEffect.AttachTypes=DISA\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [HIT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [GUN]\nDamage=10\nRange=5\nWarhead=HIT\nOmniFire=yes\nFireInTransport=yes\n\
         [AttachEffectTypes]\n0=DISA\n[DISA]\nDuration=-1\nDisableWeapons=yes\n",
        47,
    );
    let rider = spawn(&mut sim, &rules, "RIDER", "Russians", 20, 20);
    let transport = spawn(&mut sim, &rules, "TRANSPORT", "Russians", 21, 20);
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 24, 20);
    sim.substrate
        .entities
        .get_mut(rider)
        .expect("rider")
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::boarded_for_test(
            transport, true,
        ));
    assert_eq!(
        fire_error_for(&sim, &rules, rider, "RIDER", target),
        FireError::Ok
    );
    sim.update_phobos_attach_effects(transport, &rules);
    assert_eq!(
        fire_error_for(&sim, &rules, rider, "RIDER", target),
        FireError::Range
    );
}

/// A non-empty list keeps every instance field through the save codec, not
/// only through JSON.
#[test]
fn nonempty_list_roundtrips_through_the_save_codec() {
    let effect = cumulative_effect(6, 2);
    let mut list = AttachEffectList::default();
    attach_with(&mut list, &effect, 0);
    {
        let instance = list.instance_mut(0).unwrap();
        instance.hold_anim(7);
        instance.mark_discarded();
        instance.set_counts_for_test(3, 2);
        instance.start_armor_timer(0, 3);
        instance.start_reflect_timer(0, 4);
        instance.set_recreation_delay_for_test(9);
        instance.set_source_for_test(Some(AttachSource {
            invoker: Some(3),
            source: Some(4),
            invoker_house: Some(crate::sim::intern::InternedId::from_index(5)),
        }));
    }
    let bytes = crate::util::save_codec::serialize(&list).expect("serialize");
    let back: AttachEffectList = crate::util::save_codec::deserialize(&bytes).expect("deserialize");
    assert_eq!(back, list);
}

/// `Duration.ApplyFirepowerMult` and `Duration.ApplyArmorMultOnTarget` fold
/// the invoker's firepower and the target's armor into the duration at
/// attach time (`AttachEffectClass.cpp:528..555`), and only for a positive
/// duration.
#[test]
fn duration_multipliers_apply_only_to_positive_durations() {
    let mut scaled = effect(100);
    scaled.duration_apply_firepower_mult = true;
    scaled.duration_apply_armor_mult_on_target = true;
    let mut list = AttachEffectList::default();
    let outcome = list.attach(
        0,
        AttachEffectParams {
            duration_override: 80,
            delay: -1,
            ..AttachEffectParams::default()
        },
        &scaled,
        AttachPolicy::default(),
        Some(AttachSource {
            invoker: Some(1),
            ..AttachSource::default()
        }),
        &[],
        AttachEffectDurationFactors {
            firepower: 2.0,
            armor: 4.0,
        },
    );
    assert!(matches!(outcome, AttachOutcome::Attached { index: 0, .. }));
    assert_eq!(list.instances()[0].remaining(), 40, "80 * 2 / 4");

    let plain = effect(100);
    let mut list = AttachEffectList::default();
    list.attach(
        0,
        AttachEffectParams {
            delay: -1,
            ..AttachEffectParams::default()
        },
        &plain,
        AttachPolicy::default(),
        None,
        &[],
        AttachEffectDurationFactors {
            firepower: 2.0,
            armor: 4.0,
        },
    );
    assert_eq!(
        list.instances()[0].remaining(),
        100,
        "without the two keys the duration is unchanged"
    );

    let zero = effect(0);
    let mut list = AttachEffectList::default();
    list.attach(
        0,
        AttachEffectParams {
            delay: -1,
            ..AttachEffectParams::default()
        },
        &zero,
        AttachPolicy::default(),
        None,
        &[],
        AttachEffectDurationFactors {
            firepower: 2.0,
            armor: 4.0,
        },
    );
    assert_eq!(
        list.instances()[0].remaining(),
        0,
        "a zero duration is not scaled"
    );
}

/// `AttachEffectClass`'s constructor counts the new type's own unrestricted
/// `ArmorMultiplier`; a later `RefreshDuration` does not count it again,
/// because the target's AE product already has it. The reapply's own
/// `DurationOverrides` value selects 200 for that refresh.
#[test]
fn construction_folds_the_new_armor_multiplier_once() {
    let mut armored = effect(100);
    armored.duration_apply_armor_mult_on_target = true;
    armored.armor_multiplier = 0.5;

    let mut list = AttachEffectList::default();
    attach_with(&mut list, &armored, 0);
    assert_eq!(list.instances()[0].remaining(), 200, "100 / 0.5");

    list.attach(
        0,
        AttachEffectParams {
            duration_override: 200,
            delay: -1,
            ..AttachEffectParams::default()
        },
        &armored,
        AttachPolicy::default(),
        None,
        &[AttachEffectDurationFactors {
            firepower: 1.0,
            armor: 0.5,
        }],
        AttachEffectDurationFactors::default(),
    );
    assert_eq!(
        list.instances()[0].remaining(),
        400,
        "the target's product has the own 0.5 once"
    );
}

/// `Animation.TemporalAction` is applied by the warped target's pass after
/// the shield's temporal arm (`TemporalClass_AI` -> `AI_Temporal`), and a
/// normal AI visit clears the pause.
#[test]
fn temporal_action_pauses_the_effect_animation() {
    let (mut sim, rules) = art_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [Warheads]\n0=HIT\n\
         [HIT]\nAttachEffect.AttachTypes=GLOW\n\
         [AttachEffectTypes]\n0=GLOW\n\
         [GLOW]\nDuration=100\nAnimation=PULSE\n\
         Animation.TemporalAction=Temporal\n",
        "[PULSE]\nRate=900\nEnd=4\n",
        &[("PULSE", 4)],
        45,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    let warhead = sim.interner.intern("HIT");
    attach_by_warhead(&mut sim, &rules, target, warhead);
    sim.update_phobos_attach_effects(target, &rules);
    let anim = sim
        .entities()
        .get(target)
        .unwrap()
        .phobos_attach_effects()
        .instances()[0]
        .anim()
        .expect("the effect animation");
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(target)
        .unwrap();
    entity.set_temporal_for_test(
        status,
        crate::sim::temporal::TemporalState::warped_by_for_test(1),
    );
    crate::sim::attach_effect::update_phobos_attach_effects_temporal(
        target,
        &rules,
        &mut crate::sim::attach_effect::AttachEffectAnimOwners {
            object_placement_scope_depth: sim.object_placement_scope_depth(),
            substrate: &mut sim.substrate,
            interner: &mut sim.interner,
            building_upgrade_art_names: &sim.building_upgrade_art_names,
            terrain_objects: &mut sim.terrain_objects,
            ore_growth_config: &sim.ore_growth_config,
            ore_growth_state: &mut sim.ore_growth_state,
            houses: &sim.houses,
            session: &sim.session,
            rng: &mut sim.scenario_rng,
            native_unique_ids: &mut sim.native_unique_ids,
            fog: &mut sim.fog,
            lifecycle_test_events: &mut sim.lifecycle_test_events,
            sounds: &mut sim.sound_events,
            projectiles: &mut sim.projectiles,
            waves: &mut sim.waves,
            expiry_listeners: &mut sim.expiry_listeners,
            resolved_terrain: &mut sim.map.resolved_terrain,
            shared_cell_dummy: &sim.map.shared_cell_dummy,
            overlay_grid: &mut sim.map.overlay_grid,
            smudge_grid_slot: &mut sim.map.smudge_grid,
            dirty_cells: &mut sim.dirty_cells,
            power_states: &sim.power_states,
            alpha_shapes: &mut sim.alpha_shapes,
        },
    );
    let runtime = sim.substrate.anims.get(anim).unwrap().runtime().clone();
    assert!(runtime.temporal_paused, "Temporal freezes Anim+11A");
    assert!(
        !runtime.paused,
        "Temporal alone does not set the pause byte"
    );

    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(target)
        .unwrap();
    entity.set_temporal_for_test(status, crate::sim::temporal::TemporalState::default());
    sim.update_phobos_attach_effects(target, &rules);
    assert!(
        !sim.substrate
            .anims
            .get(anim)
            .unwrap()
            .runtime()
            .temporal_paused,
        "the next normal AI visit clears the temporal freeze"
    );
}

/// `CumulativeAnimations.RestartOnChange=no` keeps one anim and swaps its type
/// through `ChangeAnimType(restart=false)`, preserving the frame percentage.
/// The first permanent layer keeps the anim when a second one lands.
#[test]
fn cumulative_restart_off_changes_the_animation_in_place() {
    let (mut sim, rules) = art_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [Warheads]\n0=HIT\n\
         [HIT]\nAttachEffect.AttachTypes=STACK\n\
         [AttachEffectTypes]\n0=STACK\n\
         [STACK]\nDuration=-1\nCumulative=yes\nCumulative.MaxCount=2\n\
         CumulativeAnimations=ONE,TWO\nCumulativeAnimations.RestartOnChange=no\n",
        "[ONE]\nRate=900\nEnd=10\n[TWO]\nRate=900\nEnd=20\n",
        &[("ONE", 10), ("TWO", 20)],
        46,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    let warhead = sim.interner.intern("HIT");
    let attach = |sim: &mut Simulation| {
        attach_by_warhead(sim, &rules, target, warhead);
    };
    attach(&mut sim);
    sim.update_phobos_attach_effects(target, &rules);
    assert_eq!(
        rules.attach_effect_types().types()[0].cumulative_animation(2),
        Some("TWO"),
        "the catalog reads the cumulative list"
    );
    assert!(
        rules.art().anim_runtime_config("TWO").is_some(),
        "fixed art registers the second cumulative type"
    );
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .phobos_attach_effects()
            .instances()
            .len(),
        1,
        "the first layer is attached"
    );
    let first = sim
        .entities()
        .get(target)
        .unwrap()
        .phobos_attach_effects()
        .instances()[0]
        .anim()
        .expect("the first cumulative animation");
    sim.substrate.anims.get_mut(first).unwrap().jump_to_frame(5);

    attach(&mut sim);
    sim.update_phobos_attach_effects(target, &rules);
    let second = sim
        .entities()
        .get(target)
        .unwrap()
        .phobos_attach_effects()
        .instances()[0]
        .anim()
        .expect("the changed cumulative animation");
    assert_eq!(second, first, "in-place type change keeps the AnimClass");
    let live = sim.substrate.anims.get(first).unwrap();
    assert_eq!(
        sim.interner.resolve(live.type_id()),
        "TWO",
        "the second layer selects the second cumulative animation"
    );
    assert_eq!(live.runtime().current_frame, 10, "5 of 10 becomes 10 of 20");
}

/// `Animation.ResetOnReapply` kills the old animation on the refresh and the
/// next AI visit creates a fresh one.
#[test]
fn reset_on_reapply_recreates_the_animation() {
    let (mut sim, rules) = art_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [Warheads]\n0=HIT\n\
         [HIT]\nAttachEffect.AttachTypes=GLOW\n\
         [AttachEffectTypes]\n0=GLOW\n\
         [GLOW]\nDuration=100\nAnimation=PULSE\nAnimation.ResetOnReapply=yes\n",
        "[PULSE]\nRate=900\nEnd=4\n",
        &[("PULSE", 4)],
        47,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    let warhead = sim.interner.intern("HIT");
    let attach = |sim: &mut Simulation| {
        attach_by_warhead(sim, &rules, target, warhead);
    };
    attach(&mut sim);
    sim.update_phobos_attach_effects(target, &rules);
    let first = sim
        .entities()
        .get(target)
        .unwrap()
        .phobos_attach_effects()
        .instances()[0]
        .anim()
        .expect("the first effect animation");

    attach(&mut sim);
    let anim_after_refresh = sim
        .entities()
        .get(target)
        .unwrap()
        .phobos_attach_effects()
        .instances()[0]
        .anim();
    assert!(
        anim_after_refresh.is_none(),
        "RefreshDuration kills the old animation"
    );
    sim.update_phobos_attach_effects(target, &rules);
    let second = sim
        .entities()
        .get(target)
        .unwrap()
        .phobos_attach_effects()
        .instances()[0]
        .anim()
        .expect("the recreated effect animation");
    assert_ne!(second, first, "the fresh AnimClass is a new instance");
}

/// `Duration=-1` never runs out: `RefreshDuration` keeps the negative value,
/// `HasExpired` is `!Duration` and `IsActiveIgnorePowered` is `Duration`, so
/// a warhead's effect (`Delay` -1) lasts, and a finite hit replaces it
/// because `CreateAndAttach` compares `duration >= Duration` as plain ints.
#[test]
fn a_warheads_permanent_effect_stays_active_with_its_animation() {
    let (mut sim, rules) = art_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [Warheads]\n0=HIT\n1=BRIEF\n\
         [HIT]\nAttachEffect.AttachTypes=GLOW\n\
         [BRIEF]\nAttachEffect.AttachTypes=GLOW\nAttachEffect.DurationOverrides=2\n\
         [AttachEffectTypes]\n0=GLOW\n\
         [GLOW]\nDuration=-1\nFirepowerMultiplier=1.5\nAnimation=PULSE\n",
        "[PULSE]\nRate=900\nEnd=4\n",
        &[("PULSE", 4)],
        48,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    let hit = sim.interner.intern("HIT");
    let brief = sim.interner.intern("BRIEF");
    attach_by_warhead(&mut sim, &rules, target, hit);
    for frame in 0..30 {
        sim.update_phobos_attach_effects(target, &rules);
        let entity = sim.entities().get(target).unwrap();
        let instances = entity.phobos_attach_effects().instances();
        assert_eq!(instances.len(), 1, "frame {frame}: still attached");
        assert!(instances[0].anim().is_some(), "frame {frame}: animation");
        assert_eq!(entity.phobos_stat_multipliers().firepower, 1.5);
    }

    attach_by_warhead(&mut sim, &rules, target, brief);
    sim.update_phobos_attach_effects(target, &rules);
    assert_eq!(attach_count(&sim.substrate.entities, target), 1);
    sim.update_phobos_attach_effects(target, &rules);
    assert_eq!(attach_count(&sim.substrate.entities, target), 0);
}

/// A permanent effect behind a warhead's `InitialDelays` does nothing until
/// the delay ends.
#[test]
fn a_permanent_effect_waits_for_its_initial_delay() {
    let permanent = effect(-1);
    let mut list = AttachEffectList::default();
    list.attach(
        0,
        AttachEffectParams {
            delay: -1,
            initial_delay: 2,
            ..AttachEffectParams::default()
        },
        &permanent,
        AttachPolicy::default(),
        Some(AttachSource::default()),
        &[],
        AttachEffectDurationFactors::default(),
    );
    let effects = std::slice::from_ref(&permanent);
    assert_eq!(list.active_count(0), 0, "the delay has not run");
    list.tick_all(effects, &[], |_, _, _| false);
    assert_eq!(list.active_count(0), 0, "one delay frame is left");
    for _ in 0..2 {
        list.tick_all(effects, &[], |_, _, _| false);
    }
    assert_eq!(list.active_count(0), 1);
}

/// A type's own `Duration=-1` effect shows its animation and does not enter
/// its re-creation `Delays`, which `AI` arms only at `Duration == 0`.
#[test]
fn a_types_own_permanent_effect_shows_its_animation() {
    let (mut sim, rules) = art_scene(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         AttachEffect.AttachTypes=GLOW\nAttachEffect.Delays=5\n\
         [AttachEffectTypes]\n0=GLOW\n\
         [GLOW]\nDuration=-1\nFirepowerMultiplier=1.5\nAnimation=PULSE\n",
        "[PULSE]\nRate=900\nEnd=4\n",
        &[("PULSE", 4)],
        49,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    for frame in 0..10 {
        sim.update_phobos_attach_effects(target, &rules);
        let entity = sim.entities().get(target).unwrap();
        let instance = &entity.phobos_attach_effects().instances()[0];
        assert!(instance.anim().is_some(), "frame {frame}: animation");
        assert_eq!(entity.phobos_stat_multipliers().firepower, 1.5);
    }
}

/// `DiscardOn.OwnerChange.IgnoreRevertOnExit` skips a discard that an
/// in-progress transport-exit revert caused; otherwise the direction rules
/// flag the effect.
#[test]
fn owner_change_ignore_revert_reads_the_exit_latch() {
    let (mut sim, rules) = arena_scene(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n1=OTHER\n\
         [TARGET]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [OTHER]\nStrength=1000\nSpeed=6\nArmor=none\n\
         [Warheads]\n0=HIT\n\
         [HIT]\nAttachEffect.AttachTypes=STICKY\n\
         [AttachEffectTypes]\n0=STICKY\n\
         [STICKY]\nDuration=100\nDiscardOn=ownerchange\n\
         DiscardOn.OwnerChange.HumanToComputer=yes\nDiscardOn.OwnerChange.ComputerToHuman=no\n\
         DiscardOn.OwnerChange.IgnoreRevertOnExit=yes\n",
        48,
    );
    let target = spawn(&mut sim, &rules, "TARGET", "Americans", 20, 20);
    let other = spawn(&mut sim, &rules, "OTHER", "Russians", 24, 20);
    // A non-transport cargo admission keeps the carrier relation alone.
    // It must not suppress the ordinary owner-change discard.
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(
            other, false,
        ));
    let warhead = sim.interner.intern("HIT");
    attach_by_warhead(&mut sim, &rules, target, warhead);
    let old_owner = sim.substrate.entities.get(target).unwrap().owner();
    let new_owner = sim.substrate.entities.get(other).unwrap().owner();
    let discarded = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(target)
            .unwrap()
            .phobos_attach_effects()
            .instances()[0]
            .should_be_discarded()
    };
    let change = |sim: &mut Simulation, old_owner, new_owner| {
        phobos_attach_effects_on_owner_change(
            &mut sim.substrate.entities,
            &sim.session,
            &mut sim.interner,
            &sim.houses,
            target,
            old_owner,
            new_owner,
            &rules,
        );
    };
    change(&mut sim, new_owner, old_owner);
    assert!(!discarded(&sim), "the reverse direction is disabled");
    change(&mut sim, old_owner, new_owner);
    assert!(discarded(&sim), "ordinary cargo cannot block a discard");
    change(&mut sim, new_owner, old_owner);
    assert!(
        discarded(&sim),
        "an unrelated transfer preserves a pending discard"
    );

    let set_role = |sim: &mut Simulation, role| {
        sim.substrate
            .entities
            .get_mut(target)
            .unwrap()
            .set_passenger_role_for_test(role);
    };
    use crate::sim::passenger::PassengerRole;
    set_role(&mut sim, PassengerRole::boarded_for_test(other, false));
    change(&mut sim, old_owner, new_owner);
    assert!(!discarded(&sim), "boarding cancels a pending discard");
    set_role(&mut sim, PassengerRole::default());
    change(&mut sim, old_owner, new_owner);
    assert!(discarded(&sim), "unboarded human to computer discards");
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .phobos_revert_on_exit_latch = crate::sim::auto_death::RevertOnExitLatch::held_for_test();
    change(&mut sim, old_owner, new_owner);
    assert!(!discarded(&sim), "the exit exemption also clears the flag");
}

#[test]
fn sparse_attach_effects_releases_storage_when_last_effect_expires() {
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[Countries]\n0=Americans\n\
         [VehicleTypes]\n0=TARGET\n1=PLAIN\n\
         [AttachEffectTypes]\n0=BRIEF\n\
         [TARGET]\nStrength=200\nCost=100\nSpeed=5\nOwner=Americans\n\
         AttachEffect.AttachTypes=BRIEF\nAttachEffect.Delays=-1\n\
         [PLAIN]\nStrength=200\nCost=100\nSpeed=5\nOwner=Americans\n\
         [BRIEF]\nDuration=2\nFirepowerMultiplier=1.5\n",
    );
    let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 19);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let target = sim
        .spawn_object("TARGET", "Americans", 20, 20, 0, &rules)
        .expect("spawn target");
    let plain = sim
        .spawn_object("PLAIN", "Americans", 22, 20, 0, &rules)
        .expect("spawn plain");

    assert!(
        !sim.entities()
            .get(plain)
            .unwrap()
            .phobos_attach_effects_is_stored(),
        "an unaffected entity keeps no sparse AttachEffect storage"
    );
    assert!(
        sim.entities()
            .get(target)
            .unwrap()
            .phobos_attach_effects_is_stored()
    );

    sim.update_phobos_attach_effects(target, &rules);
    let active = sim.entities().get(target).unwrap();
    assert!(active.phobos_attach_effects_is_stored());
    assert_eq!(active.phobos_stat_multipliers().firepower, 1.5);

    sim.update_phobos_attach_effects(target, &rules);
    let expired = sim.entities().get(target).unwrap();
    assert!(
        !expired.phobos_attach_effects_is_stored(),
        "expiring the last effect releases the sparse allocation"
    );
    assert_eq!(expired.phobos_stat_multipliers().firepower, 1.0);
}

/// Regression for C4: idle/steady units and buildings carrying active Phobos
/// AttachEffects must stay awake through `advance_tick` so their timers tick
/// and expire instead of freezing in `idle_sleep` / `quiet_units`.
#[test]
fn phobos_attach_effects_tick_and_expire_on_idle_objects_during_advance_tick() {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Sides]\nGDI=Americans\nNod=Russians\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [VehicleTypes]\n0=TARGET\n\
         [BuildingTypes]\n0=PILLAR\n\
         [AttachEffectTypes]\n0=BRIEF\n\
         [TARGET]\nStrength=200\nCost=100\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nOwner=Americans\n\
         AttachEffect.AttachTypes=BRIEF\nAttachEffect.Delays=-1\n\
         [PILLAR]\nStrength=400\nCost=100\nFoundation=1x1\nOwner=Americans\n\
         AttachEffect.AttachTypes=BRIEF\nAttachEffect.Delays=-1\n\
         [BRIEF]\nDuration=3\nFirepowerMultiplier=1.5\n",
    );
    let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules");
    assert!(rules.phobos());
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 29);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let unit = sim
        .spawn_object("TARGET", "Americans", 18, 18, 0, &rules)
        .expect("spawn idle unit");
    let building = sim
        .spawn_object("PILLAR", "Americans", 22, 18, 0, &rules)
        .expect("spawn idle building");
    sim.substrate
        .entities
        .finish_building_construction_for_test(building);

    assert!(
        !sim.entities()
            .get(unit)
            .unwrap()
            .phobos_attach_effects()
            .is_empty()
    );
    assert!(
        !sim.entities()
            .get(building)
            .unwrap()
            .phobos_attach_effects()
            .is_empty()
    );

    // Run full simulation ticks (which exercise idle_sleep, quiet_units, and steady_ai).
    for _ in 0..8 {
        sim.advance_tick(&[], Some(&rules), None, None, 22);
    }

    assert!(
        sim.entities()
            .get(unit)
            .unwrap()
            .phobos_attach_effects()
            .is_empty(),
        "idle unit's Phobos AttachEffect must expire during normal advance_tick"
    );
    assert!(
        sim.entities()
            .get(building)
            .unwrap()
            .phobos_attach_effects()
            .is_empty(),
        "idle building's Phobos AttachEffect must expire during normal advance_tick"
    );
}

fn convert(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    to: &str,
) -> Vec<String> {
    let target = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: to.to_owned(),
    };
    assert!(sim.convert_techno_type(
        id,
        &target,
        rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    held_effects(sim, rules, id)
}

fn held_effects(sim: &Simulation, rules: &crate::rules::ruleset::RuleSet, id: u64) -> Vec<String> {
    let types = rules.attach_effect_types();
    [
        "OWN", "KEPT", "SHARED", "FRESH", "COUNTRY", "OUTSIDE", "PICKY",
    ]
    .into_iter()
    .filter(|name| {
        let index = types.index_of(name);
        sim.entities()
            .get(id)
            .expect("live entity")
            .phobos_attach_effects()
            .instances()
            .iter()
            .any(|instance| Some(instance.type_index()) == index)
    })
    .map(str::to_owned)
    .collect()
}

fn conversion_text() -> String {
    format!(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=A\n1=B\n\
         [Americans]\nAttachEffect.AttachTypes=COUNTRY\n\
         [A]\nStrength=1000\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
         AttachEffect.AttachTypes=OWN,KEPT,SHARED\n\
         [B]\nStrength=1000\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
         AttachEffect.AttachTypes=SHARED,FRESH\n\
         [HIT]\n{ALL_HIT}\
         [EXPW]\nDamage=5\nRange=1\nWarhead=HIT\n\
         [AttachEffectTypes]\n0=OWN\n1=KEPT\n2=SHARED\n3=FRESH\n4=COUNTRY\n\
         5=OUTSIDE\n6=PICKY\n\
         [OWN]\nDuration=-1\nFirepowerMultiplier=2\nExpireWeapon=EXPW\n\
         ExpireWeapon.TriggerOn=expire\n\
         [KEPT]\nDuration=-1\nAllowTransfer.Convert=yes\n\
         [SHARED]\nDuration=-1\n\
         [FRESH]\nDuration=-1\nFirepowerMultiplier=3\n\
         [COUNTRY]\nDuration=-1\n\
         [OUTSIDE]\nDuration=-1\n\
         [PICKY]\nDuration=-1\nAffectTypes=A\n"
    )
}

/// Phobos `TechnoExt::UpdateSelfOwnedAttachEffects`: the old type's own
/// effects leave unless the new type attaches them or
/// `AllowTransfer.Convert=yes`, effects from the country or from outside
/// stay when they admit the new type, and the new type's own list attaches.
#[test]
fn a_type_conversion_swaps_the_types_own_effects() {
    let (mut sim, rules) = arena_scene(&conversion_text(), 17);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .get_mut(&owner)
        .expect("arena house")
        .set_country_for_test(Some(owner));
    let unit = spawn(&mut sim, &rules, "A", "Americans", 20, 20);
    for name in ["OUTSIDE", "PICKY"] {
        let index = rules.attach_effect_types().index_of(name).unwrap();
        let mut list = sim
            .substrate
            .entities
            .get_mut(unit)
            .unwrap()
            .take_phobos_attach_effects();
        list.attach(
            index,
            AttachEffectParams::default(),
            &rules.attach_effect_types().types()[index],
            AttachPolicy::default(),
            Some(AttachSource {
                invoker: None,
                source: Some(1),
                invoker_house: None,
            }),
            &[],
            AttachEffectDurationFactors::default(),
        );
        sim.substrate
            .entities
            .get_mut(unit)
            .unwrap()
            .set_phobos_attach_effects(list);
    }
    sim.update_phobos_attach_effects(unit, &rules);
    let firepower = |sim: &Simulation| {
        sim.entities()
            .get(unit)
            .unwrap()
            .phobos_stat_multipliers()
            .firepower
    };
    assert_eq!(firepower(&sim), 2.0);
    assert_eq!(
        held_effects(&sim, &rules, unit),
        ["OWN", "KEPT", "SHARED", "COUNTRY", "OUTSIDE", "PICKY"]
    );

    assert_eq!(
        convert(&mut sim, &rules, unit, "B"),
        ["KEPT", "SHARED", "FRESH", "COUNTRY", "OUTSIDE"]
    );
    assert_eq!(
        attach_count(&sim.substrate.entities, unit),
        5,
        "the shared effect is not added again"
    );
    assert_eq!(health(&sim, unit), 995, "OWN's expire weapon went off");
    assert_eq!(
        firepower(&sim),
        3.0,
        "the new type's effect works before the unit's next frame"
    );

    assert_eq!(
        convert(&mut sim, &rules, unit, "A"),
        ["OWN", "KEPT", "SHARED", "COUNTRY", "OUTSIDE"]
    );
}

/// The expire weapon fires under the new type's effects, a running reload
/// takes a new `ROFMultiplier.ApplyOnCurrentTimer` once, and an effect the
/// country attached is not taken for the old type's own.
#[test]
fn a_type_conversion_applies_the_new_effects_at_once() {
    let text = format!(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=A\n1=B\n\
         [Americans]\nAttachEffect.AttachTypes=COUNTRY\n\
         [A]\nStrength=100\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
         AttachEffect.AttachTypes=OWN\n\
         [B]\nStrength=100\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
         AttachEffect.AttachTypes=GUARD\n\
         [HIT]\n{ALL_HIT}\
         [EXPW]\nDamage=500\nRange=1\nWarhead=HIT\n\
         [AttachEffectTypes]\n0=OWN\n1=GUARD\n2=COUNTRY\n\
         [OWN]\nDuration=-1\nExpireWeapon=EXPW\nExpireWeapon.TriggerOn=expire\n\
         [GUARD]\nDuration=-1\nArmorMultiplier=10\nROFMultiplier=0.5\n\
         ROFMultiplier.ApplyOnCurrentTimer=yes\n\
         [COUNTRY]\nDuration=-1\n"
    );
    let (mut sim, rules) = arena_scene(&text, 17);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .get_mut(&owner)
        .expect("arena house")
        .set_country_for_test(Some(owner));
    let unit = spawn(&mut sim, &rules, "A", "Americans", 20, 20);
    sim.update_phobos_attach_effects(unit, &rules);
    let frame = sim.session.binary_frame() as i32;
    sim.substrate
        .entities
        .rearm_timer_mut(unit)
        .expect("live unit")
        .start(frame, 80);

    assert_eq!(convert(&mut sim, &rules, unit, "B"), ["COUNTRY"]);
    assert!(sim.substrate.entities.is_object_alive(unit));
    assert_eq!(health(&sim, unit), 50, "GUARD's armor covers the blast");
    let reload = |sim: &mut Simulation| {
        sim.substrate
            .entities
            .rearm_timer_mut(unit)
            .expect("live unit")
            .remaining(frame)
    };
    assert_eq!(reload(&mut sim), 40);
    sim.update_phobos_attach_effects(unit, &rules);
    assert_eq!(
        reload(&mut sim),
        40,
        "the first frame does not scale it again"
    );
}

/// A unit killed by an expire weapon stays stored for the rest of the frame,
/// so a group conversion can still reach it: the dead unit takes no effects
/// from its new type and its old ones fire nothing more.
#[test]
fn a_type_conversion_gives_a_dead_unit_nothing() {
    let text = format!(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=A\n1=B\n2=NEAR\n\
         [A]\nStrength=100\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
         AttachEffect.AttachTypes=OWN\n\
         [B]\nStrength=100\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
         AttachEffect.AttachTypes=FRESH\n\
         [NEAR]\nStrength=5000\nSpeed=6\nArmor=none\n\
         [HIT]\nCellSpread=2\nPercentAtMax=1\n{ALL_HIT}\
         [EXPW]\nDamage=500\nRange=1\nWarhead=HIT\n\
         [AttachEffectTypes]\n0=OWN\n1=FRESH\n\
         [OWN]\nDuration=-1\nExpireWeapon=EXPW\nExpireWeapon.TriggerOn=expire\n\
         [FRESH]\nDuration=-1\nExpireWeapon=EXPW\nExpireWeapon.TriggerOn=expire\n"
    );
    let (mut sim, rules) = arena_scene(&text, 17);
    let unit = spawn(&mut sim, &rules, "A", "Americans", 20, 20);
    let near = spawn(&mut sim, &rules, "NEAR", "Americans", 21, 20);
    sim.update_phobos_attach_effects(unit, &rules);

    convert(&mut sim, &rules, unit, "B");
    assert!(!sim.substrate.entities.is_object_alive(unit));
    let after_first = health(&sim, near);
    assert!(
        after_first < 5000,
        "OWN's expire weapon reached the neighbour"
    );

    let held = convert(&mut sim, &rules, unit, "A");
    assert!(!held.contains(&"OWN".to_owned()), "{held:?}");
    assert_eq!(health(&sim, near), after_first, "no second blast");
}

/// Phobos `RevengeWeapon` type key through `ReceiveDamage`'s `0x702672`
/// hook: the dying victim fires its weapon at the direct killer, under
/// `RevengeWeapon.AffectsHouse`, and the killer warhead's
/// `SuppressRevengeWeapons`/`.Types` can filter it.
fn revenge_damage(phobos: bool, victim_extra: &str, killer_extra: &str) -> i32 {
    let text = format!(
        "[General]\nPhobos={}\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=ATTACKER\n1=VICTIM\n\
         [WeaponTypes]\n0=REV\n\
         [Projectiles]\n0=P\n[P]\nInviso=yes\n\
         [Warheads]\n0=KILLWH\n1=REVWH\n\
         [KILLWH]\n{killer_extra}{ALL_HIT}\
         [REVWH]\n{ALL_HIT}\
         [REV]\nDamage=37\nRange=5\nROF=20\nSpeed=100\nProjectile=P\nWarhead=REVWH\n\
         [ATTACKER]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nSight=6\n\
         [VICTIM]\nOwner=Russians\nStrength=100\nArmor=heavy\nSpeed=6\nSight=6\n\
         RevengeWeapon=REV\n{victim_extra}",
        if phobos { "yes" } else { "no" }
    );
    let (mut sim, rules) = arena_scene(&text, 0x5A7E);
    let attacker = spawn(&mut sim, &rules, "ATTACKER", "Americans", 10, 10);
    let victim = spawn(&mut sim, &rules, "VICTIM", "Russians", 11, 10);
    let coords = {
        let (target, status) = sim.entities().get_with_status(victim).expect("victim");
        crate::sim::movement::ground_pose::object_get_coords(
            target,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    if sim.native_unique_ids.is_none() {
        sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
    }
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: victim,
        source_id: attacker,
        target: crate::sim::projectile::ProjectileTarget::Entity(victim),
        impact: crate::sim::projectile::ProjectileCoord::new(coords.x, coords.y, coords.z),
        payload: crate::sim::projectile::ProjectilePayload::new(
            1000,
            sim.interner.intern("KILLWH"),
            None,
            false,
        ),
        reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
    };
    let mut run = crate::sim::combat::world_receiver::ReceiverRun::default();
    crate::sim::combat::world_receiver::commit_projectiles(
        &mut sim,
        &mut run,
        &[detonation],
        &rules,
        None,
    );
    run.finish();
    assert!(
        !sim.substrate.entities.is_object_alive(victim),
        "the fixture hit kills the victim"
    );
    500 - health(&sim, attacker)
}

#[test]
fn autofire_revenge_weapon_fires_at_the_killer_and_respects_the_house_gate() {
    assert_eq!(revenge_damage(true, "", ""), 37, "default AffectsHouse=all");
    assert_eq!(
        revenge_damage(true, "RevengeWeapon.AffectsHouse=enemies\n", ""),
        37,
        "enemies include the hostile killer"
    );
    assert_eq!(
        revenge_damage(true, "RevengeWeapon.AffectsHouse=allies\n", ""),
        0,
        "an allied gate does not fire at a hostile killer"
    );
    assert_eq!(
        revenge_damage(true, "RevengeWeapon.AffectsHouses=owner\n", ""),
        0,
        "the legacy alias is honoured by the runtime"
    );
    assert_eq!(
        revenge_damage(false, "", ""),
        0,
        "Phobos off leaves the stock death without a revenge shot"
    );
}

#[test]
fn autofire_revenge_suppress_weapons_filters_all_or_named_killer_warheads() {
    assert_eq!(
        revenge_damage(true, "", "SuppressRevengeWeapons=yes\n"),
        0,
        "an empty Types list suppresses every revenge weapon"
    );
    assert_eq!(
        revenge_damage(
            true,
            "",
            "SuppressRevengeWeapons=yes\nSuppressRevengeWeapons.Types=OTHER\n",
        ),
        37,
        "a non-matching Types list leaves REV alone"
    );
    assert_eq!(
        revenge_damage(
            true,
            "",
            "SuppressRevengeWeapons=yes\nSuppressRevengeWeapons.Types=REV\n",
        ),
        0,
        "a matching Types entry suppresses REV"
    );
    assert_eq!(
        revenge_damage(
            true,
            "",
            "SuppressRevengeWeapons=no\nSuppressRevengeWeapons.Types=REV\n",
        ),
        37,
        "SuppressRevengeWeapons.Types has no effect while the switch is no"
    );
}

fn invoker_owner_scene() -> (Simulation, crate::rules::ruleset::RuleSet) {
    arena_scene(
        &format!(
            "[General]\nPhobos=yes\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=ATTACKER\n1=VICTIM\n2=KILLER\n\
             [WeaponTypes]\n0=EXPW\n1=REV\n\
             [Projectiles]\n0=P\n[P]\nInviso=yes\n\
             [Warheads]\n0=EXPWH\n1=REVWH\n\
             [EXPWH]\n{ALL_HIT}\
             [REVWH]\n{ALL_HIT}\
             [EXPW]\nDamage=10\nRange=1\nSpeed=100\nProjectile=P\nWarhead=EXPWH\n\
             [REV]\nDamage=37\nRange=5\nSpeed=100\nProjectile=P\nWarhead=REVWH\n\
             [ATTACKER]\nStrength=500\nArmor=heavy\nSpeed=6\n\
             [VICTIM]\nStrength=500\nArmor=heavy\nSpeed=6\n\
             [KILLER]\nStrength=500\nArmor=heavy\nSpeed=6\n\
             [AttachEffectTypes]\n0=EXPIRE\n1=REVENGE\n\
             [EXPIRE]\nDuration=-1\nExpireWeapon=EXPW\n\
             ExpireWeapon.TriggerOn=death\nExpireWeapon.UseInvokerAsOwner=yes\n\
             [REVENGE]\nDuration=-1\nRevengeWeapon=REV\n\
             RevengeWeapon.AffectsHouse=enemies\n\
             RevengeWeapon.UseInvokerAsOwner=yes\n"
        ),
        0x7412,
    )
}

fn attach_with_invoker(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    target: u64,
    effect_name: &str,
    invoker: u64,
    invoker_house: crate::sim::intern::InternedId,
) {
    let catalog = rules.attach_effect_types();
    let index = catalog.index_of(effect_name).expect("effect type");
    let mut list = sim
        .substrate
        .entities
        .get_mut(target)
        .expect("target")
        .take_phobos_attach_effects();
    list.attach(
        index,
        AttachEffectParams {
            delay: -1,
            ..AttachEffectParams::default()
        },
        &catalog.types()[index],
        AttachPolicy::default(),
        Some(AttachSource {
            invoker: Some(invoker),
            source: Some(1),
            invoker_house: Some(invoker_house),
        }),
        &[],
        AttachEffectDurationFactors::default(),
    );
    sim.substrate
        .entities
        .get_mut(target)
        .expect("target")
        .set_phobos_attach_effects(list);
}

/// `ExpireWeapon.UseInvokerAsOwner` resolves the live invoker's current
/// house, not the house retained when the effect was attached.
#[test]
fn expire_weapon_use_invoker_as_owner_tracks_live_invoker_owner() {
    let (mut sim, rules) = invoker_owner_scene();
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    let invoker = spawn(&mut sim, &rules, "ATTACKER", "Americans", 20, 20);
    let victim = spawn(&mut sim, &rules, "VICTIM", "Russians", 21, 20);
    attach_with_invoker(&mut sim, &rules, victim, "EXPIRE", invoker, americans);
    sim.change_owner(invoker, russians);
    let detonations = attach_effect_death_detonations(
        &sim.substrate.entities,
        &mut sim.interner,
        sim.map.resolved_terrain.as_ref(),
        victim,
        &rules,
    );
    assert_eq!(detonations.len(), 1);
    assert_eq!(detonations[0].source_id, invoker);
    assert_eq!(detonations[0].payload.source_house(), Some(russians));
}

/// `RevengeWeapon.UseInvokerAsOwner` gates on the live invoker owner first;
/// when that fails `AffectsHouse`, it retries with null invoker and the
/// retained `InvokerHouse`.
#[test]
fn revenge_weapon_use_invoker_as_owner_falls_back_to_invoker_house() {
    let (mut sim, rules) = invoker_owner_scene();
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    let invoker = spawn(&mut sim, &rules, "ATTACKER", "Americans", 20, 20);
    let victim = spawn(&mut sim, &rules, "VICTIM", "Russians", 21, 20);
    let killer = spawn(&mut sim, &rules, "KILLER", "Russians", 22, 20);
    attach_with_invoker(&mut sim, &rules, victim, "REVENGE", invoker, americans);
    let detonations = revenge_weapon_detonations(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.houses,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        victim,
        killer,
        None,
        &rules,
    );
    assert_eq!(detonations.len(), 1);
    assert_eq!(detonations[0].source_id, invoker);
    assert_eq!(detonations[0].payload.source_house(), Some(americans));

    // The live invoker now belongs to the killer's house, so its current
    // owner is rejected by AffectsHouse=enemies while InvokerHouse still
    // passes; Phobos emits a null-invoker shot with the retained house.
    sim.change_owner(invoker, russians);
    let detonations = revenge_weapon_detonations(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.houses,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        victim,
        killer,
        None,
        &rules,
    );
    assert_eq!(detonations.len(), 1);
    assert_eq!(
        detonations[0].source_id,
        crate::sim::combat::RAD_NO_ATTACKER
    );
    assert_eq!(detonations[0].payload.source_house(), Some(americans));
}

/// Removing the invoker makes both `ExpireWeapon` and `RevengeWeapon` use
/// `InvokerHouse` with a null source.
#[test]
fn removed_invoker_uses_retained_invoker_house_for_both_weapons() {
    let (mut sim, rules) = invoker_owner_scene();
    let americans = sim.interner.intern("Americans");
    let invoker = spawn(&mut sim, &rules, "ATTACKER", "Americans", 20, 20);
    let victim = spawn(&mut sim, &rules, "VICTIM", "Russians", 21, 20);
    let killer = spawn(&mut sim, &rules, "KILLER", "Russians", 22, 20);
    attach_with_invoker(&mut sim, &rules, victim, "EXPIRE", invoker, americans);
    attach_with_invoker(&mut sim, &rules, victim, "REVENGE", invoker, americans);
    assert!(
        sim.entities_mut_for_test().remove(invoker).is_some(),
        "invoker removed"
    );

    let expire = attach_effect_death_detonations(
        &sim.substrate.entities,
        &mut sim.interner,
        sim.map.resolved_terrain.as_ref(),
        victim,
        &rules,
    );
    assert_eq!(expire.len(), 1);
    assert_eq!(expire[0].source_id, crate::sim::combat::RAD_NO_ATTACKER);
    assert_eq!(expire[0].payload.source_house(), Some(americans));

    let revenge = revenge_weapon_detonations(
        &sim.substrate.entities,
        &mut sim.interner,
        &sim.houses,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        victim,
        killer,
        None,
        &rules,
    );
    assert_eq!(revenge.len(), 1);
    assert_eq!(revenge[0].source_id, crate::sim::combat::RAD_NO_ATTACKER);
    assert_eq!(revenge[0].payload.source_house(), Some(americans));
}

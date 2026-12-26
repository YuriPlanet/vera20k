//! The crush loop of `UnitClass::Crush_Or_Prescatter_Cell @ 0x007416A0`,
//! run through `Simulation::per_cell_process` on retail rules.
use super::*;
use crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::OccupancyGridFixtures;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::object_has_trigger_tag;
use crate::sim::world::house_by_trigger_selector;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

#[test]
fn crush_sound_uses_the_victims_concrete_type() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    use crate::rules::sound_ini::SoundRegistry;
    use std::sync::Arc;

    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str("[InfantryTypes]\n0=SAME\n[SAME]\nCrushSound=First\n"),
        None,
        IniFile::empty(),
        Arc::new(SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=First\n",
        ))),
        Arc::default(),
    )
    .unwrap();
    let rules = owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(None),
            &IniFile::from_str("[BuildingTypes]\n0=SAME\n[SAME]\nCrushSound=Unknown\n"),
        )
        .unwrap()
        .into_parts()
        .0;
    assert_eq!(rules.object("SAME").unwrap().crush_sound, None);
    let mut interner = crate::sim::intern::StringInterner::new();
    let mut victim =
        crate::sim::game_entity::GameEntity::test_default(1, "SAME", "Americans", 3, 4);
    victim.set_type_ref_for_test(interner.intern("SAME"));
    interner.bind_types(&rules);
    let mut sounds = crate::sim::world::FrameChannel::default();
    for category in [EntityCategory::Infantry, EntityCategory::Structure] {
        victim.set_category_for_test(category);
        crate::sim::movement::bump_crush::emit_crush_kill_sounds_at(
            &victim,
            crate::sim::components::DriveCoord::cell(3, 4, 0),
            &rules,
            &mut interner,
            &mut sounds,
        );
    }
    assert_eq!(
        sounds.len(),
        1,
        "only the actual Infantry type has a bound cue"
    );
    assert!(matches!(sounds[0],
        crate::sim::world::SimSoundEvent::EntityCrushed { crush_sound_id, .. }
            if interner.resolve(crush_sound_id) == "First"));
}

/// Stock Attack and Move orders reach capture and crushing. The authored map
/// shares a recurring destroyed Tag between the controller and its captive:
/// Action14 gives both to Russians. Retail releases captures in victim +170,
/// before RecordKill raises event7, so that action takes the released captive
/// back. A release deferred until UnInit instead leaves it American.
#[test]
fn retail_crush_releases_captives_before_destroyed_tag_changes_house() {
    use crate::sim::command::{Command, CommandEnvelope};

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
    let mut sim = crate::sim::world::Simulation::with_seed(0x7418E5);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.fog = crate::sim::vision::FogState::new(32, 32);
    sim.set_input_delay_ticks(0);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.resolve_rule_animation_lists(&rules);
    let original_owner = sim.interner.intern("Americans");
    let controller_owner = sim.interner.intern("Russians");
    // Two human skirmish players issue their own ordinary orders.
    for owner in [original_owner, controller_owner] {
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner,
                0,
                Some(owner),
                true,
                0,
                10,
            ));
    }
    let controller = sim
        .spawn_object("YURI", "Russians", 14, 16, 0, &rules)
        .unwrap();
    let captive = sim
        .spawn_object("MTNK", "Americans", 14, 12, 0, &rules)
        .unwrap();
    // Keep the player's House active while its tank is controlled.
    sim.spawn_object("E1", "Americans", 2, 2, 0, &rules)
        .unwrap();
    sim.queue_command(CommandEnvelope::new(
        controller_owner,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: controller,
            target_id: captive,
        },
    ));
    for _ in 0..180 {
        let commands = sim.take_due_commands();
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if sim
            .substrate
            .entities
            .get(captive)
            .unwrap()
            .seldom
            .mind_control
            .controller()
            == Some(controller)
        {
            break;
        }
    }
    let captured = sim.substrate.entities.get(captive).unwrap();
    assert_eq!(
        captured.seldom.mind_control.controller(),
        Some(controller),
        "ordinary weapon captures; controller={:?}, captive={:?}",
        sim.substrate
            .entities
            .get_with_hot(controller)
            .map(|(entity, hot)| {
                (
                    hot.status().is_object_alive(),
                    hot.health().current(),
                    hot.mission().current(),
                    hot.attack_target().target(),
                    entity.position,
                )
            }),
        sim.substrate
            .entities
            .get_with_hot(captive)
            .map(|(entity, hot)| {
                (
                    hot.status().is_object_alive(),
                    hot.health().current(),
                    hot.mission().current(),
                    entity.position,
                )
            })
    );
    assert_eq!(captured.owner(), controller_owner);
    let manager = sim
        .substrate
        .entities
        .get(controller)
        .unwrap()
        .capture_manager()
        .unwrap();
    assert_eq!(manager.victims().collect::<Vec<_>>(), [captive]);
    assert_eq!(manager.original_owner(captive), Some(original_owner));
    let ring = sim
        .substrate
        .anims
        .iter()
        .find_map(|(id, anim)| {
            (anim.owner_entity() == Some(captive)
                && sim.interner.resolve(anim.type_id())
                    == rules.mind_control.controlled_anim.as_deref().unwrap())
            .then_some(*id)
        })
        .expect("ordinary capture attaches its controlled animation");

    // Spawn after capture so an idle fortress cannot shoot the controller
    // during setup; its first frame receives the Move through the controller.
    let crusher = sim
        .spawn_object("BFRT", "Americans", 10, 16, 64, &rules)
        .unwrap();

    // This is an explicit map control over physical retail actors/rules, not
    // a claim that a stock map already authors this Tag association.
    let country = rules.trigger_house_type_index("Russians").unwrap().0;
    assert_eq!(
        house_by_trigger_selector(
            &sim.interner,
            &sim.session,
            &sim.houses,
            i32::from(country),
            &rules
        ),
        Some(controller_owner)
    );
    let map = crate::map::map_file::MapFile::from_bytes(
        format!(
            "[Map]\nSize=0,0,32,32\nLocalSize=0,0,32,32\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
          [Triggers]\nKILLED=Russians,<none>,Killed,0,1,1,1,0\n\
          [Tags]\nTAG=2,Killed,KILLED\n\
          [Events]\nKILLED=1,7,0,0\n\
          [Actions]\nKILLED=1,14,0,{country},0,0,0,0,A\n",
        )
        .as_bytes(),
    )
    .unwrap();
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &Default::default(),
        None,
        None,
        None,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        controller,
        Some("TAG"),
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        captive,
        Some("TAG"),
    );
    assert!(object_has_trigger_tag(&sim.trigger_runtime, controller));
    assert!(object_has_trigger_tag(&sim.trigger_runtime, captive));
    sim.queue_command(CommandEnvelope::new(
        original_owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: crusher,
            target_rx: 18,
            target_ry: 16,
        },
    ));
    for _ in 0..1200 {
        let commands = sim.take_due_commands();
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if !sim.substrate.entities.is_object_alive(controller) {
            assert!(sim.sound_events().iter().any(|event| matches!(event,
                crate::sim::world::SimSoundEvent::EntityCrushed { crush_sound_id, .. }
                    if sim.interner.resolve(*crush_sound_id) == rules.object("YURI").unwrap().crush_sound.as_deref().unwrap())),
                "the controller dies in the live crush loop, rather than gunfire");
            assert!(
                sim.substrate
                    .entities
                    .get(crusher)
                    .unwrap()
                    .veterancy
                    .raw()
                    .bits()
                    > 0,
                "the fortress receives kill credit"
            );
            if let Some((controller, core)) = sim.substrate.entities.get_with_core(controller) {
                assert!(
                    core.health().current() > 0,
                    "crushing retires without a fatal HP store"
                );
                assert_eq!(controller.capture_manager().unwrap().count(), 0);
            }
            assert!(
                sim.anim(ring).is_none(),
                "the controlled animation was released"
            );
            let released = sim.substrate.entities.get(captive).unwrap();
            assert_eq!(released.seldom.mind_control.controller(), None);
            assert_eq!(
                released.owner(),
                controller_owner,
                "destroyed Tag changes the already released captive back to Russians"
            );
            return;
        }
    }
    panic!(
        "ordinary Move must crush the hostile controller: crusher={:?}, controller={:?}",
        sim.substrate.entities.get_with_hot(crusher).map(|(entity, hot)| (
            &entity.position,
            entity.owner(),
            hot.mission().current()
        )),
        sim.substrate.entities.get_with_hot(controller).map(|(entity, hot)| (
            &entity.position,
            entity.owner(),
            hot.mission().current()
        ))
    );
}

/// A Battle Fortress driven onto a Grizzly crushes it, and the victim's
/// vtable `+0x170` (`0x007418E5` -> `0x00746D60`) runs Death_Explosion
/// (`0x00738680`): one Scenario pick from `Explosion=`, its anim at the
/// tank's Location (stock vehicles author no `DestroyAnim=`), before the
/// kill is recorded and the tank is UnInit. Having crushed a Unit, the
/// level fortress then tilts forwards.
#[test]
fn a_battle_fortress_crushing_a_tank_plays_its_death_explosion() {
    let Some(mut rules) = retail_unlayered_rules_with_art() else {
        return;
    };
    // Asset binding gives each anim type its SHP frame count; the count is
    // not under test.
    for name in rules.object("MTNK").unwrap().explosion_anims.clone() {
        rules.bind_anim_frame_count_for_test(&name, 20);
    }
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x7418E5);
    let fortress = sim
        .spawn_object("BFRT", "Russians", 10, 10, 0, &rules)
        .expect("BFRT spawns");
    let tank = sim
        .spawn_object("MTNK", "Americans", 12, 10, 0, &rules)
        .expect("MTNK spawns");
    // The tank stands a little off the fortress's centre, inside the crush
    // distance, so its Location is not the crusher's.
    let mut position = sim.substrate.entities.get(fortress).unwrap().position;
    let centre = position_world_coord(&position);
    position.put_world_xy([centre.x + 40, centre.y - 24]);
    sim.substrate.entities.get_mut(tank).unwrap().position = position;
    sim.substrate.occupancy = OccupancyGrid::rebuild(&sim.substrate.entities);
    let location = position_world_coord(&position);
    let object = rules.object("MTNK").unwrap();
    let mut replay = sim.scenario_rng.clone();
    assert!(object.destroy_anims.is_empty());
    let explosion = &object.explosion_anims;
    let expected = explosion[(replay.next_u32() % explosion.len() as u32) as usize].clone();
    assert!(sim.substrate.anims.iter().next().is_none());
    sim.per_cell_process(
        fortress,
        PerCellReason::Arrival,
        &rules,
        None,
        &mut FrameEffects::default(),
    )
    .unwrap();
    assert!(!sim.substrate.entities.is_object_alive(tank), "crushed");
    let played: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| {
            let coord = anim.world_coord();
            (
                sim.interner.resolve(anim.type_id()).to_string(),
                (coord.x, coord.y, coord.z),
            )
        })
        .collect();
    assert_eq!(played, [(expected, (location.x, location.y, location.z))]);
    assert_eq!(sim.scenario_rng.state(), replay.state());
    // The crush tail (`0x00741939..0x00741954`): the level fortress tilts.
    let rocking = sim
        .substrate
        .entities
        .get(fortress)
        .unwrap()
        .rocking()
        .unwrap();
    assert_eq!(rocking.native_bits()[3], 0xbd4c_cccd);
}

/// Ares UnitClass_CrushCell_CrushDamage (hook 0x7418AA): crushing a type
/// with `CrushDamage=` damages the crusher with its `CrushDamage.Warhead`;
/// an explicit `none` warhead deals nothing.
#[test]
fn ares_crush_damage_hurts_the_crusher() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let crush = |warhead: &str| {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(&format!(
                "[VehicleTypes]\n0=TANK\n[InfantryTypes]\n0=SPIKE\n[Warheads]\n0=SPIKEWH\n\
                 [TANK]\nStrength=300\nArmor=heavy\nCrusher=yes\nSpeed=4\n\
                 [SPIKE]\nStrength=50\nArmor=none\nCrushable=yes\nCrushDamage=40\n\
                 CrushDamage.Warhead={warhead}\n\
                 [SPIKEWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )),
        )
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x7418AA);
        let tank = sim
            .spawn_object("TANK", "Russians", 10, 10, 0, &rules)
            .unwrap();
        let spike = sim
            .spawn_object("SPIKE", "Americans", 12, 10, 0, &rules)
            .unwrap();
        let mut position = sim.substrate.entities.get(tank).unwrap().position;
        let centre = position_world_coord(&position);
        position.put_world_xy([centre.x + 16, centre.y]);
        sim.substrate.entities.get_mut(spike).unwrap().position = position;
        sim.substrate.occupancy = OccupancyGrid::rebuild(&sim.substrate.entities);
        sim.per_cell_process(
            tank,
            PerCellReason::Arrival,
            &rules,
            None,
            &mut FrameEffects::default(),
        )
        .unwrap();
        let crushed = !sim.substrate.entities.is_object_alive(spike);
        (
            crushed,
            sim.substrate.entities.health(tank).unwrap().current(),
        )
    };
    assert_eq!(crush("SPIKEWH"), (true, 260));
    assert_eq!(crush("none"), (true, 300));
}

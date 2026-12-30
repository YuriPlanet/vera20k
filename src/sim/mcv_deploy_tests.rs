use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::deploy::can_deploy_slash_unload;
use crate::sim::house_state::HouseState;
use crate::sim::movement::FacingClass;
use crate::sim::world::TickResult;

fn fixture(kind: &str, facing: u8, rot: u8, deploy_facing: u8) -> (Simulation, RuleSet, u64) {
    fixture_with_sound(kind, facing, rot, deploy_facing, None)
}

fn fixture_with_sound(
    kind: &str,
    facing: u8,
    rot: u8,
    deploy_facing: u8,
    sound: Option<&str>,
) -> (Simulation, RuleSet, u64) {
    let sound_line = sound.map_or(String::new(), |s| format!("DeploySound={s}\n"));
    let text = format!(
        "[InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0={kind}\n[BuildingTypes]\n0=YARD\n[{kind}]\nStrength=1000\nSpeed=5\nROT={rot}\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nDeploysInto=YARD\n{sound_line}[YARD]\nStrength=1000\nConstructionYard=yes\nDeployFacing={deploy_facing}\n[Unload]\nRate=0.016\n[Clear]\nBuildable=yes\n"
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str("[YARD]\nFoundation=4x3\n"),
    )
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    // No house AI/opponent defeat system in these command/locomotor fixtures.
    let id = sim
        .spawn_object(kind, "Americans", 20, 22, facing, &rules)
        .unwrap();
    (sim, rules, id)
}
#[test]
fn mcv_conversion_uses_the_editions_positional_sound_only_on_success() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::sound_ini::SoundRegistry;
    use crate::sim::world::SimSoundEvent;

    let sounds = SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=DropCue\n1=SlamCue\n"));
    for (ra2, key, facing, expected) in [
        (true, "DropCue", 128, Some("DropCue")),
        (true, "Unknown", 128, None),
        (true, "DropCue", 0, None),
        (false, "DropCue", 128, Some("VehicleCue")),
    ] {
        crate::util::ra2_launch::set_override(ra2);
        let (mut sim, mut rules, id) = fixture_with_sound("AMCV", facing, 5, 4, Some("VehicleCue"));
        let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
            "[AudioVisual]\nBuildingDrop={key}\nBuildingSlam=SlamCue\n"
        )));
        layers.push(
            crate::rules::native_processing::RulesLayerKind::Scenario,
            IniFile::from_str("[AudioVisual]\nBuildingDrop=Unregistered\n"),
        );
        let processed = layers
            .process_with_fixed_art_and_sounds(&IniFile::empty(), &sounds)
            .unwrap();
        rules.bind_type_sound_references(&processed, &sounds);
        let (unit, unit_status) = sim.entities().get_with_status(id).unwrap();
        let owner = unit.owner();
        let location = crate::sim::movement::ground_pose::object_location(
            unit,
            unit_status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        assert!(sim.deploy_mcv(id, &rules, None, &mut FrameEffects::default()));
        assert_eq!(yards(&sim), usize::from(facing == 128));
        let cues: Vec<_> = sim
            .sound_events()
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::VocAt {
                    sound_id,
                    audible_to,
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    world_z_leptons,
                } => {
                    assert!(ra2);
                    assert_eq!(*audible_to, Some([owner; 2]));
                    let coord = crate::sim::anim_class::AnimWorldCoord::from_cell_sub_z(
                        *rx, *ry, *sub_x, *sub_y, 0,
                    );
                    assert_eq!(
                        [coord.x, coord.y, *world_z_leptons],
                        [location.x, location.y, location.z]
                    );
                    Some(sound_id.name_in(&rules))
                }
                SimSoundEvent::EntityDeployed {
                    deploy_sound_id,
                    world,
                } => {
                    assert!(!ra2);
                    assert_eq!(*world, location.into());
                    Some(sim.interner.resolve(*deploy_sound_id))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            cues,
            expected.as_slice(),
            "ra2={ra2} key={key} facing={facing}"
        );
    }
    crate::util::ra2_launch::clear_override();
}

fn tick(sim: &mut Simulation, rules: &RuleSet, command: Option<Command>) -> TickResult {
    let cmds: Vec<_> = command
        .into_iter()
        .map(|cmd| {
            CommandEnvelope::new(
                sim.interner.get("Americans").unwrap(),
                sim.session.tick() + 1,
                cmd,
            )
        })
        .collect();
    let grid = sim.map.path_grid.clone();
    sim.advance_tick(&cmds, Some(rules), grid.as_deref(), None, 22)
}
fn yards(sim: &Simulation) -> usize {
    sim.substrate
        .entities
        .values_with_status()
        .filter(|(e, status)| !status.is_dying() && sim.interner.resolve(e.type_ref()) == "YARD")
        .count()
}

/// The yard an MCV deploys into in frame D builds up from its type's Buildup
/// control. The conversion removes the current Logic object; the compacting
/// cursor skips its appended yard that frame. Its first visit at D+1 promotes
/// Construction after the body; the first handler at D+2 begins the raw clock.

/// Phobos `IronCurtain.KeptOnDeploy` / `ForceShield.KeptOnDeploy`: a
/// converting MCV carries an active curtain when the type's key (else the
/// `[CombatDamage]` global) allows it. Both globals default to yes.
#[test]
fn deploy_carries_the_curtain_only_when_kept_on_deploy_allows_it() {
    use crate::sim::superweapon::invulnerability::{
        InvulnKind, apply_invulnerability, is_invulnerable,
    };

    let fixture = |vehicle_extra: &str, extra: &str| {
        let text = format!(
            "[InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
             [MCV]\nStrength=1000\nSpeed=5\nROT=5\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nDeploysInto=YARD\n{vehicle_extra}\
             [YARD]\nStrength=1000\nConstructionYard=yes\nDeployFacing=0\n\
             [Unload]\nRate=0.016\n[Clear]\nBuildable=yes\n{extra}"
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&text),
            &IniFile::from_str("[YARD]\nFoundation=4x3\n"),
        )
        .unwrap();
        rules.set_phobos_for_test(true);
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let id = sim
            .spawn_object("MCV", "Americans", 20, 22, 0, &rules)
            .unwrap();
        (sim, rules, id)
    };

    for (kind, vehicle_extra, combat_extra, carried) in [
        ("IronCurtain", "", "", true),
        (
            "IronCurtain",
            "",
            "[CombatDamage]\nIronCurtain.KeptOnDeploy=no\n",
            false,
        ),
        (
            "IronCurtain",
            "IronCurtain.KeptOnDeploy=yes\n",
            "[CombatDamage]\nIronCurtain.KeptOnDeploy=no\n",
            true,
        ),
        ("ForceShield", "", "", true),
        (
            "ForceShield",
            "",
            "[CombatDamage]\nForceShield.KeptOnDeploy=no\n",
            false,
        ),
        ("ForceShield", "ForceShield.KeptOnDeploy=yes\n", "", true),
    ] {
        let (mut sim, rules, id) = fixture(vehicle_extra, combat_extra);
        let kind = match kind {
            "IronCurtain" => InvulnKind::IronCurtain,
            _ => InvulnKind::ForceShield,
        };
        let frame = sim.session.binary_frame();
        apply_invulnerability(
            sim.substrate.entities.get_mut(id).unwrap(),
            frame,
            1000,
            kind,
        );
        assert!(is_invulnerable(
            sim.substrate.entities.get(id).unwrap().invulnerability(),
            frame
        ));
        tick(&mut sim, &rules, Some(Command::DeployMcv { entity_id: id }));
        let mut yard = None;
        for _ in 0..200 {
            tick(&mut sim, &rules, None);
            yard = sim
                .substrate
                .entities
                .values_with_status()
                .find(|(e, status)| !status.is_dying() && e.category().is_structure())
                .map(|(e, _)| e.stable_id());
            if yard.is_some() {
                break;
            }
        }
        let yard = yard.expect("the MCV converts");
        let carried_state = sim
            .substrate
            .entities
            .get(yard)
            .unwrap()
            .invulnerability()
            .copied();
        assert_eq!(
            carried_state.is_some(),
            carried,
            "{kind:?} {vehicle_extra:?} {combat_extra:?}"
        );
        if let Some(state) = carried_state {
            assert_eq!(state.kind(), kind);
        }
    }
}

/// The reverse conversion, a Building with `UndeploysInto`, asks the same
/// question of the Building it leaves behind: Phobos `SyncInvulnerability`
/// reads `pFrom`'s type, so the yard's own key decides, not the MCV's.
#[test]
fn undeploy_carries_the_curtain_only_when_kept_on_deploy_allows_it() {
    use crate::sim::superweapon::invulnerability::{
        InvulnKind, apply_invulnerability, is_invulnerable,
    };

    let fixture = |building_extra: &str, extra: &str| {
        let text = format!(
            "[InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
             [MCV]\nStrength=1000\nSpeed=5\nROT=5\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nDeploysInto=YARD\n\
             [YARD]\nStrength=1000\nDeployFacing=0\nUndeploysInto=MCV\n{building_extra}\
             [Unload]\nRate=0.016\n[Clear]\nBuildable=yes\n{extra}"
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&text),
            &IniFile::from_str("[YARD]\nFoundation=4x3\n"),
        )
        .unwrap();
        rules.set_phobos_for_test(true);
        // A building without a Buildup control cannot be sold or undeployed.
        rules.set_buildup_control_for_test("YARD", [0, 31, 1]);
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let id = sim
            .spawn_object_at_height("YARD", "Americans", 20, 22, 0, 0, &rules)
            .unwrap();
        (sim, rules, id)
    };

    for (kind, building_extra, combat_extra, carried) in [
        ("IronCurtain", "", "", true),
        (
            "IronCurtain",
            "IronCurtain.KeptOnDeploy=yes\n",
            "[CombatDamage]\nIronCurtain.KeptOnDeploy=no\n",
            true,
        ),
        (
            "ForceShield",
            "",
            "[CombatDamage]\nForceShield.KeptOnDeploy=no\n",
            false,
        ),
    ] {
        let (mut sim, rules, yard) = fixture(building_extra, combat_extra);
        let kind = match kind {
            "IronCurtain" => InvulnKind::IronCurtain,
            _ => InvulnKind::ForceShield,
        };
        let frame = sim.session.binary_frame();
        apply_invulnerability(
            sim.substrate.entities.get_mut(yard).unwrap(),
            frame,
            1000,
            kind,
        );
        assert!(is_invulnerable(
            sim.substrate.entities.get(yard).unwrap().invulnerability(),
            frame
        ));
        assert!(sim.undeploy_building(
            yard,
            false,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        let (entity, mission) = sim.substrate.entities.get_mut_with_mission(yard).unwrap();
        entity.finish_pack_up_for_test(mission);
        sim.advance_tick(&[], Some(&rules), None, None, 22);
        let mcv = sim
            .substrate
            .entities
            .values()
            .find(|e| sim.interner.resolve(e.type_ref()) == "MCV")
            .expect("the yard undeploys")
            .stable_id();
        let carried_state = sim
            .substrate
            .entities
            .get(mcv)
            .unwrap()
            .invulnerability()
            .copied();
        assert_eq!(
            carried_state.is_some(),
            carried,
            "{kind:?} {building_extra:?} {combat_extra:?}"
        );
        if let Some(state) = carried_state {
            assert_eq!(state.kind(), kind);
        }
    }
}

/// Original construction route rows pin the subsequent 29x1 completion.
#[test]
fn a_deployed_yard_completes_its_buildup_after_the_conversion_frame() {
    let (mut sim, mut rules, id) = fixture("SMCV", 0, 5, 4);
    rules.set_buildup_control_for_test("YARD", [0, 29, 1]);
    tick(&mut sim, &rules, Some(Command::DeployMcv { entity_id: id }));
    let mut converted = None;
    let mut completed = None;
    for _ in 0..200 {
        let frame = sim.session.binary_frame();
        tick(&mut sim, &rules, None);
        let yard = sim
            .substrate
            .entities
            .iter_with_hot()
            .find(|(_, e, hot)| !hot.status().is_dying() && e.category().is_structure())
            .map(|(_, e, hot)| (e, hot.mission()));
        if let Some((yard, yard_mission)) = yard {
            converted.get_or_insert(frame);
            if !yard.building_up(yard_mission) {
                completed = Some(frame);
                break;
            }
        }
    }
    let converted = converted.expect("the MCV converts");
    assert_eq!(completed, Some(converted + 2 + 28));
}

#[test]
fn pending_turn_roundtrips_through_save_and_hashes_its_latches() {
    let (mut sim, rules, id) = fixture("AMCV", 0, 5, 4);
    tick(&mut sim, &rules, Some(Command::DeployMcv { entity_id: id }));
    tick(&mut sim, &rules, None);
    let hash = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .mcv_deploy_pending
        .set_for_test(false);
    assert_ne!(hash, sim.state_hash());
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .mcv_deploy_pending
        .set_for_test(true);
    assert!(rules.object("AMCV").unwrap().move_sound.is_empty());
    let sound = sim.substrate.entities.move_sound(id).unwrap();
    assert!(!sound.is_active());
    assert_eq!(sound.countdown(), 3);
    let data = crate::sim::snapshot::GameSnapshot::save_validated(&sim, 1, 2, "pending MCV", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&data).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    // A save carries no map: the load re-installs the scenario's cells.
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    // Retail's save reader deliberately reinitializes Scenario RNG. Align the
    // control run to that documented load contract before comparing continuation.
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let loaded_sound = restored.substrate.entities.move_sound(id).unwrap();
    assert!(!loaded_sound.is_active());
    assert_eq!(loaded_sound.countdown(), 0);
    // The turn refreshed Foot+540 despite the empty MoveSound vector.
    // FootLoad4DB60D..4DB624 resets it; align that one load transition too,
    // without reloading the control's deployment/facing/mission authority.
    sim.substrate.restore_move_sound_state_after_load(id);
    assert_eq!(sim.state_hash(), restored.state_hash());
    for _ in 0..80 {
        let a = tick(&mut sim, &rules, None);
        let b = tick(&mut restored, &rules, None);
        assert_eq!(a.spawned_entities, b.spawned_entities);
        assert_eq!(sim.state_hash(), restored.state_hash());
    }
    assert_eq!(yards(&restored), 1);
}
#[test]
fn facing_matches_original_drive_oracle() {
    let vectors: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/mcv_deploy_oracle.json")).unwrap();
    for row in vectors["turns"].as_array().unwrap() {
        let rate = row["rate"].as_u64().unwrap() as u16;
        if !rate.is_multiple_of(256) {
            continue;
        } // native sub-byte rates are outside rules ROT constructor
        let mut facing =
            FacingClass::new(row["start"].as_u64().unwrap() as u16, (rate / 256) as u8);
        let target = row["target"].as_u64().unwrap() as u16;
        facing.set(target, 100);
        if row["duplicate_at_one"].as_bool().unwrap_or(false) {
            facing.set(target, 101);
        }
        assert_eq!(
            facing.current(100 + row["elapsed"].as_u64().unwrap() as u32),
            row["current"].as_u64().unwrap() as u16,
            "{row}"
        );
    }
}

#[test]
fn continuation_result_and_rotation_edge_match_original_blocks() {
    let v: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/mcv_deploy_oracle.json")).unwrap();
    for row in v["mission_branches"].as_array().unwrap() {
        let kind = row["kind"].as_str().unwrap();
        if kind == "state0" {
            continue;
        } // state0 includes the separate path reset/radio handoff
        let (mut sim, _rules, id) = fixture("AMCV", 64, 5, 4);
        let (e, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(id)
            .unwrap();
        hot.status_mut()
            .death_mut_for_test()
            .set_dying_for_test(row["alive"].as_u64().unwrap() == 0);
        e.seldom
            .mcv_deploy_pending
            .set_for_test(row["flag"].as_u64().unwrap() != 0);
        e.navigation.set_nav_com_for_test(
            (row["nav"].as_u64().unwrap() != 0)
                .then_some(crate::sim::components::NavTargetRef::cell(30, 30)),
        );
        hot.mission_mut()
            .set_handler_state(if kind == "initial" { 1 } else { 2 });
        if kind == "initial" {
            finish_initial_attempt(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.session,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.ext_modules,
                id,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            );
        } else {
            finish_retry(&mut sim.substrate, id, row["result"].as_u64().unwrap() != 0);
        }
        let (e, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
        assert_eq!(
            hot.mission().handler_state(),
            row["out_state"].as_u64().unwrap() as u32,
            "{row}"
        );
        assert_eq!(
            e.seldom.mcv_deploy_pending.is_pending(),
            row["out_flag"].as_u64().unwrap() != 0,
            "{row}"
        );
    }
}

/// Event9's4C77C7 query must not find a factory after its Mark removal just
/// because the retained entity still has its old foundation/position.
#[test]
fn cell_building_query_deploy_ignores_a_stored_unmarked_factory() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    assert!(rules.object("GAWEAP").unwrap().weapons_factory);
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
        .unwrap();
    assert!(sim.unmark_entity_remove(factory, crate::sim::world::UninitContext::new(&rules)));
    let mcv = sim
        .spawn_object("AMCV", "Americans", 21, 21, 0, &rules)
        .unwrap();
    assert!(crate::sim::deploy::issue_order(
        &mut sim,
        mcv,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.entities().mission(mcv).unwrap().queued().known(),
        Some(MissionType::Unload)
    );
}

/// CanDeploySlashUnload asks vt+0x37C at `0x00700E47`: EMP or a running death
/// count refuses it, and a refused pending deploy keeps the original retry
/// byte (`deploy_admission` in tools/mcv_deploy_oracle.json).
#[test]
fn deploy_admission_matches_the_original_rows() {
    let native = crate::test_fixture::json("tools/mcv_deploy_oracle.json");
    let int = |value: &serde_json::Value| value.as_i64().unwrap() as i32;
    for row in native["deploy_admission"].as_array().unwrap() {
        let (mut sim, rules, id) = fixture("AMCV", 64, 5, 4);
        let unit = sim.substrate.entities.get_mut(id).unwrap();
        unit.set_emp_remaining_for_test(int(&row["emp_counter"]));
        sim.substrate
            .entities
            .unit_death_counter_mut_for_test(id)
            .unwrap()
            .set_for_test(int(&row["death_frame"]));
        let allowed = row["result"]["allowed"].as_bool().unwrap();
        assert_eq!(
            can_deploy_slash_unload(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                Some(&sim.substrate.raw_cell_occupation),
                sim.map.zone_grid.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                id,
                &rules
            ),
            allowed,
            "{row}"
        );
        if row["entry"] == "unit_deploy" && !allowed {
            let unit = sim.substrate.entities.get_mut(id).unwrap();
            unit.seldom.mcv_deploy_pending.set_for_test(true);
            assert!(!sim.deploy_mcv(
                id,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::empty()
            ));
            let pending = sim
                .substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .mcv_deploy_pending;
            assert_eq!(
                i32::from(pending.is_pending()),
                int(&row["result"]["deploy_retry"]),
                "{row}"
            );
        }
    }
}

#[test]
fn try_to_deploy_sites_match_the_original_table() {
    let vectors: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/mcv_deploy_oracle.json")).unwrap();
    let native: Vec<(i16, i16)> = vectors["try_to_deploy_sites"]
        .as_array()
        .unwrap()
        .iter()
        .map(|site| {
            (
                site[0].as_i64().unwrap() as i16,
                site[1].as_i64().unwrap() as i16,
            )
        })
        .collect();
    assert_eq!(native, TRY_TO_DEPLOY_SITES);
}

/// Phobos `[AI] AIAutoDeployMCV=` (`UnitClass_Mission_Guard_AIAutoDeployMCV @
/// 0x740A11`): with the key off, a base-building computer house that already
/// owns a Construction Yard no longer queues Unload in Guard.
#[test]
fn ai_auto_deploy_mcv_skips_the_guard_unload_with_a_yard() {
    let text = "[General]\nAIAlternateProductionCreditCutoff=2000\n[AI]\nBuildConst=YARD\n\
        [BuildingTypes]\n0=YARD\n[VehicleTypes]\n0=AMCV\n\
        [YARD]\nStrength=1000\nConstructionYard=yes\n\
        [AMCV]\nStrength=1000\nSpeed=5\nDeploysInto=YARD\n\
        [Clear]\nBuildable=yes\n";
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(text),
        &IniFile::from_str("[YARD]\nFoundation=2x2\n[AMCV]\n"),
    )
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 10_000, 10));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_ai_activation_for_test(crate::sim::house_state::HouseAiActivationLatches {
            auto_base_building: true,
            ..Default::default()
        });
    sim.spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    assert!(
        crate::sim::ai_base_building::owner_has_con_yard(
            &sim.substrate.entities,
            &sim.interner,
            &rules,
            owner,
        ),
        "the spawned yard is a Construction Yard"
    );
    let mcv = sim
        .spawn_object("AMCV", "AIHouse", 20, 22, 0, &rules)
        .unwrap();

    let unload = |rules: &RuleSet| {
        guard_queues_unload(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &sim.ext_modules,
            mcv,
            rules,
        )
    };
    assert!(unload(&rules), "the default still queues Unload");

    rules.general.ai_auto_deploy_mcv = false;
    rules.set_phobos_for_test(true);
    assert!(
        !unload(&rules),
        "a house that already owns a yard keeps its MCV in Guard"
    );
    rules.set_phobos_for_test(false);
    assert!(
        unload(&rules),
        "with the Phobos switch off the key does nothing"
    );
}

/// An MCV keeps its target until it is deleted, except in a recording. One
/// that cannot deploy yet keeps it anyway.
#[test]
fn a_recorded_mcv_drops_its_target_when_it_deploys() {
    use crate::sim::combat::TargetKind;

    for (recorded, facing, converted) in [(true, 128, true), (false, 128, true), (true, 0, false)] {
        let (mut sim, mut rules, id) = fixture("AMCV", facing, 5, 4);
        rules.set_recording_for_test(recorded.then(|| {
            crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            )
        }));
        let enemy = sim
            .spawn_object("AMCV", "Russians", 30, 30, 0, &rules)
            .unwrap();
        let target = TargetKind::Entity(enemy);
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(Some(target));
        assert!(sim.deploy_mcv(id, &rules, None, &mut FrameEffects::default()));
        assert_eq!(yards(&sim), usize::from(converted));
        assert_eq!(
            sim.substrate.entities.attack_target_of(id),
            (!(recorded && converted)).then_some(target),
            "{recorded} {facing}"
        );
    }
}

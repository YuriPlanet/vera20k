//! Native comparisons for firing a super weapon (`tools/superweapon_oracle.py`
//! sections `click_fire` and `defense_alert`; `--check` regenerates them).

use super::{alert_super_weapon_defense, click_fire};
use crate::map::resolved_terrain::{ResolvedTerrainCell, test_grid};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::rng::SimRng;
use crate::sim::snapshot_restore::validate_ares_state_for_load;
use crate::sim::superweapon::SuperWeaponInstance;
use crate::sim::superweapon::cell_receiver_tests::{test_playfield_bounds, test_terrain_cell};
use crate::sim::superweapon::targeting::super_weapon_target_check;
use crate::sim::superweapon::two_stage::next_paid_super_weapon_selection;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;

const RULES: &str = "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
    [BuildingTypes]\n0=NAMISL\n1=YARD\n2=BIGYARD\n\
    [SuperWeaponTypes]\n0=NukeSpecial\n1=LightningStormSpecial\n2=SpyPlaneSpecial\n\
    3=PsychicDominatorSpecial\n\
    [NukeSpecial]\nType=MultiMissile\nRechargeTime=1\nAIDefendAgainst=yes\n\
    [LightningStormSpecial]\nType=LightningStorm\nRechargeTime=1\n\
    [SpyPlaneSpecial]\nType=SpyPlane\nRechargeTime=1\n\
    [PsychicDominatorSpecial]\nType=PsychicDominator\nRechargeTime=1\n\
    [NAMISL]\nStrength=1000\nNukeSilo=yes\nSuperWeapon=NukeSpecial\nFoundation=1x1\n\
    [YARD]\nStrength=1000\nFoundation=1x1\n\
    [BIGYARD]\nStrength=1000\nFoundation=4x4\n";
const ART: &str = "[NAMISL]\nFoundation=1x1\n[YARD]\nFoundation=1x1\n[BIGYARD]\nFoundation=4x4\n";
const OWNER: &str = "Americans";

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

fn rows<'a>(oracle: &'a Value, section: &str) -> &'a [Value] {
    oracle[section].as_array().unwrap()
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn cell(value: &Value) -> (u16, u16) {
    (
        u16::try_from(int(&value[0])).unwrap(),
        u16::try_from(int(&value[1])).unwrap(),
    )
}

fn rules() -> RuleSet {
    let art = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &art,
    )
    .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

/// One house on a 64x64 map whose cells stand at `levels`.
fn sim(rules: &RuleSet, human: bool, levels: &[((u16, u16), u8)]) -> Simulation {
    let mut sim = Simulation::with_seed(23);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.intern(OWNER);
    sim.houses
        .register(HouseState::new(owner, 0, None, human, 0, 10));
    sim.session.game_options_mut_for_test().super_weapons = true;
    sim.map.resolved_terrain = Some(test_grid(64, 64, |x, y| ResolvedTerrainCell {
        level: levels
            .iter()
            .find(|(at, _)| *at == (x, y))
            .map_or(0, |&(_, level)| level),
        ..test_terrain_cell(x, y)
    }));
    sim.set_playfield_bounds_for_test(Some(test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, ("fire sim", levels.to_vec()));
    sim
}

/// ClickFire on a Super in the row's state; a silo stands so a MultiMissile
/// launch is visible as `click_fire`'s result. The type flags and recharge
/// time are the row's (`SuperWeaponTypeClass +0xED/+0xEE/+0xF5/+0xB0`).
#[test]
fn click_fire_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "click_fire");
    assert_eq!(rows.len(), 126);
    let rules = rules();
    for row in rows {
        let mut sim = sim(&rules, true, &[]);
        let owner = sim.interner.intern(OWNER);
        sim.spawn_object_at_height("NAMISL", OWNER, 10, 10, 0, 0, &rules)
            .unwrap();
        let name = match int(&row["kind"]) {
            0 => "NukeSpecial",
            2 => "LightningStormSpecial",
            7 => "PsychicDominatorSpecial",
            other => panic!("Type={other}"),
        };
        let sw_type_id = sim.interner.intern(name);
        let mut sw = rules.super_weapon(name).unwrap().clone();
        sw.pre_click = flag(&row["pre_click"]);
        sw.post_click = flag(&row["post_click"]);
        sw.manual_control = flag(&row["manual"]);
        sw.recharge_time_frames = int(&row["recharge"]);
        sim.session
            .set_binary_frame_for_test(u32::try_from(int(&row["frame"])).unwrap());
        let mut instance = SuperWeaponInstance::new(sw_type_id, owner, 0);
        instance.is_active = flag(&row["granted"]);
        instance.is_ready = flag(&row["charged"]);
        instance.is_suspended = flag(&row["on_hold"]);
        instance.charge_start_tick = int(&row["start"]);
        instance.charge_duration = int(&row["left"]);
        sim.super_weapons
            .map_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(sw_type_id, instance);
        if flag(&row["dominator_active"]) {
            // A Dominator already rises (`PsyDom::Active @ 0x0053B400`).
            sim.psychic_dominator =
                super::super::psychic_dominator::PsychicDominatorState::for_test(
                    2,
                    (3, 3),
                    Some(owner),
                    None,
                );
        }
        if flag(&row["deferment"]) {
            // A storm already counts down.
            super::super::lightning_storm::start(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.interner,
                &mut sim.session,
                &mut sim.scenario_rng,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.power_states,
                &mut sim.lightning_storm,
                &sim.psychic_dominator,
                &rules,
                180,
                250,
                (3, 3),
                Some(owner),
            );
        }
        let launched = click_fire(
            &mut sim,
            &rules,
            owner,
            sw_type_id,
            None,
            &sw,
            (33, 44),
            None,
            &mut crate::sim::world::FrameEffects::default(),
            None,
            false,
        );
        let events = row["events"].as_array().unwrap();
        let called = |name: &str| events.iter().any(|event| event[0] == name);
        assert_eq!(launched, called("launch"), "{row}");
        // A refusal arm (`0x006CBAA7`, `0x006CBAD6`): native asked its
        // predicate and the row's stub answered yes. Its line prints only
        // for the row's `player` (Fire_SW's `this == PlayerPtr`); VERA
        // reports every refusal and the app posts the line for the local
        // player's house (`sound_dispatch::super_weapon_messages`).
        let player = flag(&row["player"]);
        let storm_refused = called("has_deferment") && flag(&row["deferment"]);
        let dominator_refused =
            called("psychic_dominator_active") && flag(&row["dominator_active"]);
        assert_eq!(called("storm_message"), storm_refused && player, "{row}");
        assert_eq!(
            called("dominator_message"),
            dominator_refused && player,
            "{row}"
        );
        let refusals: Vec<_> = sim
            .sound_events
            .iter()
            .filter_map(|event| match *event {
                SimSoundEvent::LightningStormRefused { owner } => Some(("storm", owner)),
                SimSoundEvent::PsychicDominatorRefused { owner } => Some(("dominator", owner)),
                // Installed Ares: SW_LightningStorm::AbortFire (10072AB0)
                // and SW_PsychicDominator::AbortFire (10070780).
                SimSoundEvent::AresSuperWeaponAborted { owner, .. } => Some((
                    if int(&row["kind"]) == 2 {
                        "storm"
                    } else {
                        "dominator"
                    },
                    owner,
                )),
                _ => None,
            })
            .collect();
        let expected: Vec<_> = [("storm", storm_refused), ("dominator", dominator_refused)]
            .into_iter()
            .filter(|&(_, refused)| refused)
            .map(|(arm, _)| (arm, owner))
            .collect();
        assert_eq!(refusals, expected, "{row}");
        let after = &sim.super_weapons[&owner][&sw_type_id];
        assert_eq!(
            (
                after.is_active,
                after.is_ready,
                after.is_suspended,
                after.charge_start_tick,
                after.charge_duration
            ),
            (
                flag(&row["granted_after"]),
                flag(&row["charged_after"]),
                flag(&row["on_hold_after"]),
                int(&row["start_after"]),
                int(&row["left_after"]),
            ),
            "{row}"
        );
    }
}

/// NPatch (NPExt bug-fix changelog item 11, issue #2936): a warp click whose
/// paired Sphere is held (low power suspends it after its target was picked)
/// refuses before Fire_SW's pairing: nothing teleports, and the Sphere keeps
/// its readiness and paused timer instead of restarting while held.
fn npatch_held_sphere_refuses_the_pre_selected_warp_with(npatch: bool, fix: bool) {
    use crate::sim::superweapon::chronosphere_tests::{SOURCE, charge_chronosphere, retail_world};
    use crate::sim::world::FrameEffects;
    let Some((mut rules, mut sim, americans)) = retail_world() else {
        return;
    };
    rules.set_npatch_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let tank = sim
        .spawn_object_at_height("MTNK", "Americans", 20, 20, 0, 0, &rules)
        .unwrap();
    let sphere = charge_chronosphere(&mut sim, americans);
    let warp = sim.interner.intern("ChronoWarpSpecial");
    assert!(sim.fire_super_weapon(
        &rules,
        americans,
        sphere,
        SOURCE,
        None,
        &mut FrameEffects::default(),
        false
    ));
    let frame = sim.session.binary_frame();
    let held = sim.super_weapons.instance_mut(&americans, &sphere).unwrap();
    assert!(
        held.suspend(true, false, frame),
        "the power drop holds the Sphere"
    );
    let state = |sim: &Simulation| {
        let sphere = &sim.super_weapons[&americans][&sphere];
        (
            sphere.is_ready,
            sphere.is_suspended(),
            sphere.charge_start_tick,
            sphere.charge_duration,
        )
    };
    let before = state(&sim);
    let launched = sim.fire_super_weapon(
        &rules,
        americans,
        warp,
        (40, 40),
        None,
        &mut FrameEffects::default(),
        false,
    );
    assert!(!launched, "the held Sphere refuses the warp");
    assert_eq!(state(&sim), before, "the Sphere keeps its charge and timer");
    assert!(
        !sim.entities().get(tank).unwrap().chrono_warp_latch(),
        "nothing teleports"
    );
}

#[test]
fn npatch_held_sphere_refuses_the_pre_selected_warp() {
    npatch_held_sphere_refuses_the_pre_selected_warp_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_held_sphere_refuses_the_pre_selected_warp() {
    npatch_held_sphere_refuses_the_pre_selected_warp_with(false, true);
}

/// The launch alert for one house, with the row's draw answer; the yard
/// stands where its GetCoords is the row's.
#[test]
fn the_launch_alert_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "defense_alert");
    assert_eq!(rows.len(), 75);
    let mut rules = rules();
    for row in rows {
        let mut levels: Vec<((u16, u16), u8)> = row["levels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|level| (cell(level), u8::try_from(int(&level[2])).unwrap()))
            .collect();
        let yard = row["yard"].as_array().map(|coords| {
            let coords: Vec<i32> = coords.iter().map(int).collect();
            // A 1x1 yard's centre is its cell's; a 4x4 one's is 512 in.
            let (kind, inset) = if coords[0] % 256 == 128 {
                ("YARD", 128)
            } else {
                ("BIGYARD", 512)
            };
            let at = (
                u16::try_from((coords[0] - inset) / 256).unwrap(),
                u16::try_from((coords[1] - inset) / 256).unwrap(),
            );
            let level = u8::try_from(i64::from(coords[2]) / crate::util::lepton::LEPTONS_PER_LEVEL)
                .unwrap();
            if level != 0 {
                levels.push((at, level));
            }
            (kind, at, coords)
        });
        rules.general.ai_super_defense_distance = int(&row["distance"]);
        rules.general.ai_super_defense_probability = row["probability"]
            .as_array()
            .unwrap()
            .iter()
            .map(int)
            .collect();
        let mut sw = rules.super_weapon("NukeSpecial").unwrap().clone();
        sw.ai_defend_against = flag(&row["defend"]);
        let mut sim = sim(&rules, flag(&row["human"]), &levels);
        let house_id = sim.interner.intern(OWNER);
        if let Some((kind, (rx, ry), coords)) = yard {
            let id = sim
                .spawn_object_at_height(kind, OWNER, rx, ry, 0, 0, &rules)
                .unwrap();
            let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
            let at = crate::sim::movement::ground_pose::object_get_coords(
                entity,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            );
            assert_eq!(
                [at.x, at.y, at.z],
                [coords[0], coords[1], coords[2]],
                "{row}"
            );
            sim.houses
                .get_mut(&house_id)
                .unwrap()
                .set_build_const_order_for_test(vec![id]);
        }
        {
            let house = sim.houses.get_mut(&house_id).unwrap();
            house.set_multiplay_passive_for_test(flag(&row["passive"]));
            house.set_difficulty_for_test(
                HouseDifficulty::from_native(int(&row["difficulty"])).unwrap(),
            );
            house.set_base_center_for_test(Some(cell(&row["base"])));
            house.set_alternate_base_center_for_test(cell(&row["alternate"]));
        }
        sim.session
            .set_binary_frame_for_test(u32::try_from(int(&row["frame"])).unwrap());
        sim.scenario_rng = SimRng::answering(0, 99, int(&row["answer"]));
        // RandomRanged's own retries draw more raw words; count its calls by
        // the cursor they leave.
        let mut drawn = sim.scenario_rng.clone();
        let native_draws = row["draws"].as_array().unwrap();
        for draw in native_draws {
            // The Scenario stream (`+0x218`), RandomRanged(0, 99).
            assert_eq!(
                (int(&draw[0]), int(&draw[1]), int(&draw[2])),
                (0x218, 0, 99)
            );
            drawn.next_range_i32_inclusive(0, 99);
        }
        let before = sim.houses[&house_id].super_weapon_defense();
        alert_super_weapon_defense(
            &sim.session,
            &mut sim.scenario_rng,
            &sim.substrate,
            &mut sim.houses,
            &sim.map.resolved_terrain,
            &rules,
            house_id,
            &sw,
            cell(&row["cell"]),
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            drawn.native_state_hex(),
            "{row}"
        );
        let after = sim.houses[&house_id].super_weapon_defense();
        if int(&row["defense_frame"]) == -100 {
            assert_eq!(after, before, "{row}");
        } else {
            assert_eq!(
                after,
                (cell(&row["defense_cell"]), int(&row["defense_frame"])),
                "{row}"
            );
        }
    }
}

fn default_build_scene(
    kind: crate::rules::superweapon_type::SuperWeaponKind,
) -> (
    Simulation,
    RuleSet,
    crate::sim::intern::InternedId,
    crate::sim::intern::InternedId,
) {
    use crate::rules::superweapon_type::{
        DeliveryType, GenericWarheadSettings, SuperWeaponKind, UnitDeliveryRules,
    };
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "{RULES}\n[Warheads]\n0=Payload\n[Payload]\nCellSpread=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(ART)).unwrap();
    let sw = rules.super_weapons.get_mut("SpyPlaneSpecial").unwrap();
    sw.kind = kind;
    match kind {
        SuperWeaponKind::GenericWarhead => {
            sw.generic_warhead = Some(GenericWarheadSettings {
                warhead: Some("Payload".into()),
                damage: 75,
            });
        }
        SuperWeaponKind::UnitDelivery => {
            sw.unit_delivery = Some(UnitDeliveryRules {
                types: vec![DeliveryType {
                    category: crate::rules::object_type::ObjectCategory::Building,
                    id: "YARD".into(),
                }],
                ..UnitDeliveryRules::default()
            })
        }
        _ => {}
    }
    let mut sim = sim(&rules, true, &[]);
    sim.session.set_binary_frame_for_test(100);
    let owner = sim.interner.get(OWNER).unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_preferred_super_weapon_target((20, 20));
    let sw_type = sim.interner.get("SpyPlaneSpecial").unwrap();
    let mut instance = SuperWeaponInstance::new(sw_type, owner, 0);
    instance.is_active = true;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type, instance);
    (sim, rules, owner, sw_type)
}

#[test]
fn default_build_refuses_forged_extension_launches_before_mutation_or_ai_rng() {
    use crate::rules::superweapon_targeting::TargetReject;
    use crate::rules::superweapon_type::SuperWeaponKind;
    for kind in [
        SuperWeaponKind::GenericWarhead,
        SuperWeaponKind::UnitDelivery,
    ] {
        let (mut sim, rules, owner, sw_type) = default_build_scene(kind);
        let before = sim.state_hash();
        assert_eq!(
            super_weapon_target_check(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.power_states,
                &sim.super_weapons,
                &rules,
                owner,
                sw_type,
                (20, 20),
                false
            ),
            Err(TargetReject::InvalidPayload)
        );
        assert!(!sim.fire_super_weapon(
            &rules,
            owner,
            sw_type,
            (20, 20),
            None,
            &mut crate::sim::world::FrameEffects::default(),
            false,
        ));
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(false);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_player_control_for_test(false);
        let before_ai = sim.state_hash();
        crate::sim::superweapon::ai_fire::try_fire(
            &mut sim,
            &rules,
            owner,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(before_ai, sim.state_hash(), "{kind:?}");
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(true);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_player_control_for_test(true);
        assert_eq!(before, sim.state_hash(), "{kind:?}");
        assert!(sim.sound_events.is_empty());
    }
}

#[test]
fn default_build_stock_launch_ignores_extension_money_and_building_tags() {
    use crate::rules::superweapon_type::{SuperWeaponBuildingRequirements, SuperWeaponKind};
    let (mut sim, mut rules, owner, sw_type) = default_build_scene(SuperWeaponKind::PsychicReveal);
    let sw = rules.super_weapons.get_mut("SpyPlaneSpecial").unwrap();
    sw.money_amount = -5000;
    sw.building_requirements = Some(SuperWeaponBuildingRequirements {
        auxiliary: vec!["YARD".into()],
        negative: Vec::new(),
    });
    assert!(crate::sim::superweapon::super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        &rules,
        owner,
        "SpyPlaneSpecial"
    ));
    let wallet = sim.houses[&owner].economy().available_money();
    assert!(
        crate::sim::superweapon::superweapon_views_for_owner(&sim, &rules, &owner)[0].can_afford
    );
    assert!(sim.fire_super_weapon(
        &rules,
        owner,
        sw_type,
        (20, 20),
        None,
        &mut crate::sim::world::FrameEffects::default(),
        false,
    ));
    assert_eq!(wallet, sim.houses[&owner].economy().available_money());
    assert!(!sim.super_weapons[&owner][&sw_type].is_ready);
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::SuperWeaponLaunched { sw_type: fired, .. } if *fired == sw_type
    )));
    rules
        .super_weapons
        .get_mut("SpyPlaneSpecial")
        .unwrap()
        .aux_building = Some("YARD".into());
    assert!(!crate::sim::superweapon::super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        &rules,
        owner,
        "SpyPlaneSpecial"
    ));
}

#[test]
fn default_build_refuses_forged_paid_commands_and_saved_selection_state() {
    use crate::rules::superweapon_type::SuperWeaponKind;
    use crate::sim::superweapon::PaidSuperWeaponSelection;
    let (mut sim, rules, owner, sw_type) = default_build_scene(SuperWeaponKind::PsychicReveal);
    let selection = PaidSuperWeaponSelection {
        source: sw_type,
        destination: sim.interner.get("NukeSpecial").unwrap(),
        sequence: 7,
    };
    let instance = sim.super_weapons.instance_mut(&owner, &sw_type).unwrap();
    instance.is_ready = false;
    instance.paid_sequence = selection.sequence;
    instance.paid_selection = Some(selection);
    let before = sim.state_hash();
    // The player load refuses the saved selection in a game without Ares;
    // forged past it, no command it could produce is admitted below.
    assert!(
        validate_ares_state_for_load(
            &sim.substrate.entities,
            &sim.super_weapons,
            &sim.unit_deliveries,
            rules.ares()
        )
        .is_err()
    );
    assert_eq!(
        next_paid_super_weapon_selection(&sim.interner, &sim.super_weapons, &rules, owner, sw_type),
        None
    );
    assert!(!sim.fire_super_weapon_selected(
        &rules,
        owner,
        sw_type,
        None,
        (20, 20),
        None,
        &mut crate::sim::world::FrameEffects::default(),
        crate::sim::superweapon::SuperWeaponTargetSource::Manual,
        Some(selection),
    ));
    assert!(!Simulation::cancel_paid_super_weapon_selection(
        &mut sim.substrate,
        &mut sim.sound_events,
        &mut sim.super_weapons,
        &rules,
        owner,
        selection,
    ));
    assert_eq!(before, sim.state_hash());
    assert!(sim.sound_events.is_empty());
}

/// One trigger's launch can spring another's (Phobos action 506): the outer
/// one goes on as a trigger's afterwards, and a click after both is a click.
#[test]
fn a_nested_trigger_launch_hands_back_to_the_outer_one() {
    use crate::sim::world::FrameEffects;
    let mut rules = rules();
    rules.set_phobos_for_test(true);
    let mut sim = sim(&rules, true, &[]);
    let owner = sim.interner.get("Americans").unwrap();
    let name = rules.super_weapon_order[1].clone();
    let outer = (
        owner,
        sim.interner.get(&rules.super_weapon_order[0]).unwrap(),
    );
    let id = sim.interner.get(&name).unwrap();
    sim.super_weapons.ensure_house_instance(owner, id, 0);
    for before in [None, Some(outer)] {
        sim.super_weapons.trigger_launch = before;
        super::launch_from_trigger(
            &mut sim,
            &rules,
            owner,
            1,
            (8, 9),
            None,
            &mut FrameEffects::default(),
        );
        assert!(
            sim.sound_events
                .take_for_test()
                .iter()
                .any(|event| matches!(
                    event,
                    SimSoundEvent::SuperWeaponLaunchedByTrigger { sw_type, .. } if *sw_type == id
                )),
            "{name} launched"
        );
        assert_eq!(sim.super_weapons.trigger_launch, before);
        assert!(!sim.super_weapons.trigger_launches(owner, id));
    }
}

/// Projection used by the native launch raiser before trigger filters.
/// This is a source-level regression fixture, not a Guest delivery test.
#[test]
fn module_super_weapon_launch_target_preserves_script_and_bot_boundaries() {
    use crate::sim::ext_state::{
        ModuleSource, claims::DomainClaims, event_types::module_super_weapon_launch_cell,
    };

    let mut claims = DomainClaims::default();
    assert!(claims.seat_bot_for_test(0, 0));
    assert!(claims.seat_bot_for_test(1, 1));
    let cell = (7, 8);
    let project = |source, owner| module_super_weapon_launch_cell(&claims, source, owner, cell);
    for source in [ModuleSource::Map, ModuleSource::Mod, ModuleSource::ModLayer(1)] {
        assert_eq!(project(source, Some(0)), Some(cell));
        assert_eq!(project(source, Some(1)), Some(cell));
    }
    assert_eq!(project(ModuleSource::Bot(0), Some(0)), Some(cell));
    assert_eq!(project(ModuleSource::Bot(1), Some(0)), None);
    assert_eq!(project(ModuleSource::Bot(0), Some(1)), None);
    assert_eq!(project(ModuleSource::Bot(2), Some(0)), None);
    assert_eq!(project(ModuleSource::Bot(0), None), None);
}

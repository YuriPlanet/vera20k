use super::*;
use crate::app::input::cursor::{capability_cursor_for_hover, cursor_id_for_feedback};
use crate::app::input::entity_pick::hover_target_at_point;
use crate::app::types::CursorId;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{
    retail_battle_rules, retail_battle_rules_for_map_with_patch,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::{FrameEffects, SimFireEvent, SimFrameOutput, Simulation, TickLane};

fn advance(sim: &mut Simulation, rules: &RuleSet) -> SimFrameOutput {
    let frame = sim
        .advance_app_frame(
            &[],
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert!(
        frame.tick.frame_committed,
        "the skirmish must still be running"
    );
    frame
}

fn air_target_scene(rules: &RuleSet, building: &str, target_owner: &str) -> (Simulation, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 5637);
    let owner = sim.intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.spawn_object("GAPOWR", "Americans", 8, 8, 0, rules)
        .unwrap();
    // Both houses need a base for the skirmish to continue past the first frame.
    sim.spawn_object("NAPOWR", "Russians", 26, 26, 0, rules)
        .unwrap();
    let defense = sim
        .spawn_object(building, "Americans", 16, 16, 0, rules)
        .unwrap();
    for _ in 0..180 {
        advance(&mut sim, rules);
        if sim.building_operational_state(defense, rules) == Some(true) {
            break;
        }
    }
    assert_eq!(
        sim.building_operational_state(defense, rules),
        Some(true),
        "{building} must be online before orders"
    );
    let kirov = sim
        .spawn_object_at_height("ZEP", target_owner, 21, 16, 0, 6, rules)
        .unwrap();
    assert!(
        sim.entities()
            .get(kirov)
            .unwrap()
            .air_spatial_bucket()
            .is_some()
    );
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    (sim, defense, kirov)
}

fn first_shot(sim: &mut Simulation, rules: &RuleSet, defense: u64) -> Option<SimFireEvent> {
    for _ in 0..180 {
        let frame = advance(sim, rules);
        if let Some(shot) = frame
            .fire_events
            .into_iter()
            .find(|shot| shot.attacker_id == defense)
        {
            return Some(shot);
        }
    }
    None
}

#[test]
fn ctrl_click_fires_at_the_players_own_airborne_unit() {
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let rules = &battle.rules;
    assert!(!rules.phobos());
    let overlays = rules.overlay_registry();
    for (kind, weapon) in [("NASAM", "RedEye2"), ("NAFLAK", "FlakWeapon")] {
        let (mut sim, defense, kirov) = air_target_scene(rules, kind, "Americans");
        let tank = sim
            .spawn_object("MTNK", "Americans", 19, 18, 0, rules)
            .unwrap();
        let (x, y) = crate::render::locomotor_visual::screen_position(
            sim.entities().get(kirov).unwrap(),
            crate::render::locomotor_visual::HighTerrainLift::Native,
        );
        let hover =
            hover_target_at_point(&sim, x, y, "Americans", false).expect("pick the airborne Kirov");
        assert_eq!(hover.stable_id, kirov);
        let cursor = capability_cursor_for_hover(
            &sim,
            &[defense],
            Some(defense),
            &hover,
            Some(rules),
            Some(overlays),
            OrderModifier::ForceFire,
            false,
            false,
            &mut Default::default(),
        );
        assert_eq!(
            cursor_id_for_feedback(cursor),
            Some(CursorId::Attack),
            "{kind}"
        );
        assert_eq!(
            object_click_release(&sim, rules, &[defense], &[defense], kirov, overlays, true),
            LeftRelease::Dispatch
        );
        let target = TargetKind::Entity(kirov);
        let orders = |target, forced| {
            attack_branch_orders(
                &sim,
                rules,
                &[defense],
                target,
                forced,
                OrderMode::Move,
                overlays,
            )
            .commands
        };
        assert!(orders(target, false).is_empty(), "ordinary friendly click");
        assert!(
            orders(TargetKind::Entity(tank), true).is_empty(),
            "ground unit"
        );
        assert!(
            orders(TargetKind::Cell(19, 17), true).is_empty(),
            "ground cell"
        );
        let click = orders(target, true);
        assert_eq!(
            click,
            [Command::Attack {
                attacker_id: defense,
                target_id: kirov
            }]
        );
        let health = sim.entities().health(kirov).unwrap().current();
        assert!(sim.apply_command("Americans", &click[0], Some(rules)));
        assert_eq!(
            sim.entities().attack_target_of(defense),
            Some(target),
            "{kind} must retain the manual target"
        );
        let shot = first_shot(&mut sim, rules, defense).expect("force-fire at the friendly Kirov");
        assert_eq!(shot.target, target);
        assert_eq!(sim.interner().resolve(shot.weapon_id), weapon);
        for _ in 0..90 {
            if sim.entities().health(kirov).unwrap().current() < health {
                break;
            }
            advance(&mut sim, rules);
        }
        assert!(
            sim.entities().health(kirov).unwrap().current() < health,
            "{kind} must damage the friendly Kirov"
        );
    }
}

#[test]
fn patriot_accepts_a_harrier_after_it_takes_off() {
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let rules = &battle.rules;
    let (mut sim, defense, _) = air_target_scene(rules, "NASAM", "Americans");
    sim.spawn_object("GAAIRC", "Americans", 10, 12, 0, rules)
        .unwrap();
    let jet = sim
        .spawn_object("ORCA", "Americans", 18, 14, 0, rules)
        .unwrap();
    let target = TargetKind::Entity(jet);
    let orders = |sim: &Simulation| {
        attack_branch_orders(
            sim,
            rules,
            &[defense],
            target,
            true,
            OrderMode::Move,
            rules.overlay_registry(),
        )
        .commands
    };
    assert!(orders(&sim).is_empty(), "a parked Harrier is on the ground");
    let enemy = sim
        .spawn_object("HTNK", "Russians", 24, 19, 0, rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: jet,
            target_id: enemy
        },
        Some(rules)
    ));
    let height = |sim: &Simulation| {
        sim.entities()
            .get(jet)
            .unwrap()
            .position
            .exact_z_leptons()
            .unwrap_or(0)
    };
    let high = crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32;
    for _ in 0..180 {
        advance(&mut sim, rules);
        if height(&sim) >= high {
            break;
        }
    }
    assert!(
        height(&sim) >= high,
        "the attack order must take the Harrier into flight"
    );
    assert_eq!(
        orders(&sim),
        [Command::Attack {
            attacker_id: defense,
            target_id: jet
        }]
    );
}

#[test]
fn battle_bunker_uses_the_air_capable_occupants_in_firing_order() {
    let Some(stock) = retail_battle_rules() else {
        return;
    };
    let (mut sim, bunker, kirov) = air_target_scene(&stock.rules, "NABNKR", "Russians");
    for kind in ["FLAKT", "GGI"] {
        let man = sim
            .spawn_object(kind, "Americans", 14, 16, 0, &stock.rules)
            .unwrap();
        assert!(
            !sim.can_enter_transport(&stock.rules, man, bunker),
            "{kind} stock admission"
        );
    }
    let conscript = sim
        .spawn_object("E2", "Americans", 15, 16, 0, &stock.rules)
        .unwrap();
    board(&mut sim, &stock.rules, conscript, bunker);
    assert_eq!(
        sim.selected_weapon_fire_error(&stock.rules, bunker, TargetKind::Entity(kirov), true),
        crate::sim::combat::fire_error::FireError::Illegal,
        "rifle against a Kirov"
    );

    // This map changes entry permission only. The guns are from the stock units.
    let patch = IniFile::from_str("[FLAKT]\nOccupier=yes\n[GGI]\nOccupier=yes");
    let Some(battle) = retail_battle_rules_for_map_with_patch("Hills.mmx", &patch) else {
        return;
    };
    let rules = &battle.rules;
    let (mut sim, bunker, kirov) = air_target_scene(rules, "NABNKR", "Russians");
    for (i, kind) in ["E2", "FLAKT", "GGI"].into_iter().enumerate() {
        let man = sim
            .spawn_object(kind, "Americans", 14, 15 + i as u16, 0, rules)
            .unwrap();
        board(&mut sim, rules, man, bunker);
    }
    for gun in ["FlakGuyAAGun", "MissileLauncher", "FlakGuyAAGun"] {
        let shot = first_shot(&mut sim, rules, bunker).expect("the bunker must acquire and fire");
        assert!(shot.occupied_building);
        assert_eq!(shot.target, TargetKind::Entity(kirov));
        assert_eq!(sim.interner().resolve(shot.weapon_id), gun);
    }
    // A seat removed before a save can leave the next port past the end.
    // The remaining elite Flak Trooper must still supply his ranked AA gun.
    let crew = sim
        .entities()
        .get(bunker)
        .unwrap()
        .passenger_role()
        .occupants()
        .ids()
        .to_vec();
    sim.entity_mut_for_test(crew[1])
        .unwrap()
        .veterancy
        .set_elite();
    let stale_port = crew.len() as i32;
    sim.entity_mut_for_test(bunker)
        .unwrap()
        .passenger_role_mut_for_test()
        .set_occupants_for_test(crew, stale_port);
    let shot = first_shot(&mut sim, rules, bunker).expect("recover the firing port");
    assert_eq!(shot.target, TargetKind::Entity(kirov));
    assert_eq!(sim.interner().resolve(shot.weapon_id), "FlakGuyAAGunE");

    let (mut sim, bunker, _) = air_target_scene(rules, "NABNKR", "Americans");
    let tank = sim
        .spawn_object("HTNK", "Russians", 19, 18, 0, rules)
        .unwrap();
    for (i, kind) in ["E2", "FLAKT"].into_iter().enumerate() {
        let man = sim
            .spawn_object(kind, "Americans", 14, 15 + i as u16, 0, rules)
            .unwrap();
        board(&mut sim, rules, man, bunker);
    }
    // A saved air shot may finish after the target has changed to a ground unit.
    let mut resumed = sim.clone();
    assert!(resumed.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: bunker,
            target_id: tank
        },
        Some(rules)
    ));
    resumed
        .entity_mut_for_test(bunker)
        .unwrap()
        .building
        .pending_building_fire = serde_json::from_value(
        serde_json::json!({"remaining_ticks":1, "fire":{"Weapon":"BunkerAir"}}),
    )
    .unwrap();
    let frame = advance(&mut resumed, rules);
    assert!(
        resumed
            .entities()
            .get(bunker)
            .unwrap()
            .building
            .pending_building_fire
            .pending()
            .is_none()
    );
    assert!(
        frame
            .fire_events
            .iter()
            .all(|shot| shot.attacker_id != bunker
                || resumed.interner().resolve(shot.weapon_id) != "FlakGuyAAGun")
    );

    for gun in ["UCM1Carbine", "FlakGuyGun"] {
        let shot = first_shot(&mut sim, rules, bunker).expect("fire on the enemy tank");
        assert_eq!(shot.target, TargetKind::Entity(tank));
        assert_eq!(sim.interner().resolve(shot.weapon_id), gun);
    }
}

fn board(sim: &mut Simulation, rules: &RuleSet, man: u64, bunker: u64) {
    assert!(sim.can_enter_transport(rules, man, bunker));
    assert!(
        crate::sim::passenger::add_garrison_occupant(
            sim,
            rules,
            man,
            bunker,
            Some(rules.overlay_registry()),
            &mut FrameEffects::default()
        )
        .unwrap()
    );
}

#[test]
fn turreted_bunker_skips_flak_against_steel_and_keeps_its_ground_healing_gun() {
    let patch = IniFile::from_str(
        "[NABNKR]\nTurretCount=1\n[FLAKT]\nOccupier=yes\n[GGI]\nOccupier=yes\nOccupyWeapon=RepairBullet\n[RepairBullet]\nDamage=-10\n[ZEP]\nArmor=steel",
    );
    let Some(battle) = retail_battle_rules_for_map_with_patch("Hills.mmx", &patch) else {
        return;
    };
    let rules = &battle.rules;
    let (mut sim, bunker, kirov) = air_target_scene(rules, "NABNKR", "Russians");
    for (i, kind) in ["FLAKT", "GGI"].into_iter().enumerate() {
        let man = sim
            .spawn_object(kind, "Americans", 14, 15 + i as u16, 0, rules)
            .unwrap();
        board(&mut sim, rules, man, bunker);
    }
    // FlakGuyWH has 0% against steel. GUARDWH has 10%.
    for _ in 0..2 {
        let shot = first_shot(&mut sim, rules, bunker).expect("the Guardian GI can hit steel");
        assert_eq!(shot.target, TargetKind::Entity(kirov));
        assert_eq!(sim.interner().resolve(shot.weapon_id), "MissileLauncher");
    }

    // Use the ordinary two-slot damage calculation for a turretless bunker.
    let patch = IniFile::from_str(
        "[GGI]\nOccupier=yes\nOccupyWeapon=RepairBullet\n[RepairBullet]\nDamage=-10",
    );
    let Some(battle) = retail_battle_rules_for_map_with_patch("Hills.mmx", &patch) else {
        return;
    };
    let rules = &battle.rules;
    let (mut sim, bunker, _) = air_target_scene(rules, "NABNKR", "Americans");
    let medic = sim
        .spawn_object("GGI", "Americans", 14, 16, 0, rules)
        .unwrap();
    board(&mut sim, rules, medic, bunker);
    let building = sim.entities().get(bunker).unwrap();
    assert_eq!(
        crate::sim::combat::combat_weapon::weapon_damage_value(
            building,
            rules.object("NABNKR").unwrap(),
            sim.entities(),
            rules,
            sim.interner()
        ),
        -10
    );
    let patient = sim
        .spawn_object("MTNK", "Americans", 18, 16, 0, rules)
        .unwrap();
    sim.entities_mut_for_test()
        .health_mut_for_test(patient)
        .unwrap()
        .set_for_test(100);
    assert_eq!(
        sim.direct_greatest_threat_for_test(
            rules,
            Some(rules.overlay_registry()),
            bunker,
            crate::sim::combat::ScanMission::Guard
        ),
        Some(TargetKind::Entity(patient))
    );
}

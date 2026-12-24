//! A vehicle's own parts of `UnitClass::ReceiveDamage`
//! (`combat::unit_damage_response`): the native rows of
//! `UnitClass::Should_Crush_It @ 0x007438F0`, the retail keys it reads, and
//! Rust regression tests of the response and the war-factory return through
//! the production receiver on retail rules.

use super::unit_damage_response::{CrushCharge, crush_distance};
use crate::rules::retail_ini_fixture::retail_unlayered_rules;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::world_receiver::{ReceiverRun, commit_entities};
use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
use crate::sim::components::NavTargetRef;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::miner::{CargoBale, ResourceType};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::Simulation;

/// `tools/unit_crush_oracle.json` `should_crush_it`: `0x007438F0` executed on
/// scratch objects, its distance through the native `Sqrt_Approx` and ftol.
/// Some exact squares root a hair short of their root and chop below it, so a
/// source 461 leptons away on an axis is still within `Crush=` 460, and
/// (326, 326, 0) is not; 460 itself roots to 460.
#[test]
fn should_crush_it_matches_native_execution() {
    let payload: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/unit_crush_oracle.json")).unwrap();
    let rows = payload["should_crush_it"].as_array().unwrap();
    assert!(rows.len() >= 20);
    for row in rows {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap();
        let int = |key: &str| input[key].as_i64().unwrap() as i32;
        let xyz = |key: &str| -> [i32; 3] {
            let v = &input[key];
            [0, 1, 2].map(|axis| v[axis].as_i64().unwrap() as i32)
        };
        let charge = CrushCharge {
            crusher: flag("crusher") || flag("ability"),
            crushable: flag("crushable"),
            distance: crush_distance(xyz("unit"), xyz("source")),
            reach: int("crush"),
            easy: int("difficulty") == HouseDifficulty::Easy as i32,
            iq: int("iq"),
            iq_auto_crush: int("iq_auto_crush"),
            disguised: flag("disguised"),
        };
        assert_eq!(
            charge.admits(),
            row["output"]["admits"].as_bool().unwrap(),
            "{}",
            input["name"]
        );
    }
}

/// Retail's reach and IQ, and its miners: of the `Harvester=` vehicles (none
/// is a `Weeder=`), the War and Chrono Miners count `Tiberium` pips over a
/// positive `Storage=`; their unloading classes count none.
#[test]
fn retail_harvesters_carry_tiberium_pips() {
    use crate::rules::object_type::PipScale::{None, Tiberium};
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    assert_eq!(rules.combat_damage.crush, 460);
    assert_eq!(rules.general.iq_auto_crush, 2);
    let miners: Vec<_> = rules
        .vehicle_ids
        .iter()
        .filter_map(|id| {
            let object = rules.object(id)?;
            (object.harvester || object.weeder).then_some((
                id.as_str(),
                object.weeder,
                object.pip_scale,
                object.storage,
            ))
        })
        .collect();
    assert_eq!(
        miners,
        [
            ("HARV", false, Tiberium, 40),
            ("HORV", false, None, 0),
            ("CMON", false, None, 0),
            ("CMIN", false, Tiberium, 20),
            ("SMON", false, None, 0),
        ]
    );
}

fn arena(rules: &RuleSet) -> Simulation {
    crate::sim::arena_fixture::rival_arena(rules, 0x7438F0)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, cell: (u16, u16)) -> u64 {
    sim.spawn_object(kind, owner, cell.0, cell.1, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

/// One `SA` hit of `damage` on `target` from `source`, through the receiver.
fn hit(sim: &mut Simulation, rules: &RuleSet, target: u64, source: u64, damage: i32) {
    hit_with(sim, rules, target, source, damage, false);
}

fn hit_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    target: u64,
    source: u64,
    damage: i32,
    ignore_defenses: bool,
) {
    hit_by(sim, rules, "SA", target, source, damage, ignore_defenses);
}

fn hit_by(
    sim: &mut Simulation,
    rules: &RuleSet,
    warhead: &str,
    target: u64,
    source: u64,
    damage: i32,
    ignore_defenses: bool,
) {
    let owner = sim
        .substrate
        .entities
        .get(source)
        .map(|entity| entity.owner());
    let warhead = sim.interner.intern(warhead);
    let flags = ReceiverCallFlags {
        ignore_defenses,
        arg6: false,
    };
    let event =
        EntityDamageEvent::direct_receiver(target, damage, 0, source, owner, warhead, flags);
    commit_entities(
        sim,
        &mut ReceiverRun::default(),
        &[event],
        None,
        rules,
        None,
        &mut Vec::new(),
    );
}

fn queued(sim: &Simulation, id: u64) -> MissionId {
    sim.substrate.entities.mission(id).unwrap().queued()
}

fn nav_com(sim: &Simulation, id: u64) -> Option<NavTargetRef> {
    sim.substrate.entities.get(id).unwrap().navigation.nav_com()
}

const MOVE: MissionId = MissionId::from_known(MissionType::Move);
const ENTER: MissionId = MissionId::from_known(MissionType::Enter);

/// A computer's Battle Fortress (`OmniCrusher=yes`, not
/// `ImmuneToPsionics=`) gassed by a Chaos Drone a cell away: the Psychedelic
/// arm's result 1 (`0x00701DBA`) reaches the Unit receiver's response
/// (`0x007384B9`), whose charge (`SetDestination(drone)`, `Queue_Mission(Move)`)
/// replaces the berserk Hunt.
#[test]
fn gassed_computer_fortress_charges_the_chaos_drone() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let fortress = spawn(&mut sim, &rules, "BFRT", "Russians", (10, 10));
    let drone = spawn(&mut sim, &rules, "CAOS", "Americans", (11, 10));
    hit_by(
        &mut sim,
        &rules,
        "PsychGasCreate",
        fortress,
        drone,
        600,
        false,
    );
    let (unit, unit_core) = sim.substrate.entities.get_with_core(fortress).unwrap();
    assert!(unit.berserk().is_active());
    assert_eq!(
        unit_core.health().current(),
        rules.object("BFRT").unwrap().strength
    );
    assert_eq!(
        nav_com(&sim, fortress),
        Some(NavTargetRef::Object { id: drone })
    );
    assert_eq!(queued(&sim, fortress), MOVE);
}

/// Phobos `[CombatDamage] AllowBerzerkOnAllies=yes` (hook `0x701D2E`): a
/// Psychedelic warhead berserks the attacker's allies unless the warhead's
/// own `AffectsAllies=no` refuses them first (`0x701CE5`).
#[test]
fn phobos_allow_berzerk_on_allies_gas_allies_and_respects_affects_allies() {
    let Some(base) = retail_unlayered_rules() else {
        return;
    };
    let gassed = |rules: &RuleSet| {
        let mut sim = arena(rules);
        let target = spawn(&mut sim, rules, "BFRT", "Russians", (10, 10));
        let source = spawn(&mut sim, rules, "CAOS", "Russians", (11, 10));
        hit_by(
            &mut sim,
            rules,
            "PsychGasCreate",
            target,
            source,
            600,
            false,
        );
        sim.substrate
            .entities
            .get(target)
            .unwrap()
            .berserk()
            .is_active()
    };

    let mut default_off = base.clone();
    default_off.set_phobos_for_test(true);
    assert!(!default_off.phobos_globals.allow_berzerk_on_allies);
    assert!(
        !gassed(&default_off),
        "allied gas stays inert without AllowBerzerkOnAllies"
    );

    let mut on = default_off.clone();
    on.phobos_globals.allow_berzerk_on_allies = true;
    assert!(gassed(&on), "AllowBerzerkOnAllies admits an allied target");

    let mut no_affects_allies = on.clone();
    no_affects_allies
        .warhead_mut("PsychGasCreate")
        .unwrap()
        .affects_allies = false;
    assert!(
        !gassed(&no_affects_allies),
        "AffectsAllies=no still refuses the allied target"
    );
}

#[test]
fn phobos_allow_berzerk_on_allies_admits_a_distinct_allied_house() {
    let Some(base) = retail_unlayered_rules() else {
        return;
    };
    let gassed = |allow: bool| {
        let mut rules = base.clone();
        rules.set_phobos_for_test(true);
        rules.phobos_globals.allow_berzerk_on_allies = allow;
        let mut sim = arena(&rules);
        let target = spawn(&mut sim, &rules, "BFRT", "Americans", (10, 10));
        let source = spawn(&mut sim, &rules, "CAOS", "Russians", (11, 10));
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        hit_by(
            &mut sim,
            &rules,
            "PsychGasCreate",
            target,
            source,
            600,
            false,
        );
        sim.substrate
            .entities
            .get(target)
            .unwrap()
            .berserk()
            .is_active()
    };
    assert!(!gassed(false), "an allied house stays inert by default");
    assert!(gassed(true), "AllowBerzerkOnAllies admits a distinct ally");
}

#[test]
fn phobos_allow_berzerk_on_allies_keeps_ares_can_target_house() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules_with_affects_owner = |affects_owner: &str| {
        retail_battle_rules_with_map_patch(&IniFile::from_str(&format!(
            "[PsychGasCreate]\nAffectsOwner={affects_owner}\n"
        )))
        .map(|retail| {
            let mut rules = retail.rules;
            rules.set_phobos_for_test(true);
            rules.set_ares_for_test(true);
            rules.phobos_globals.allow_berzerk_on_allies = true;
            rules
        })
    };
    let gassed = |rules: &RuleSet| {
        let mut sim = arena(rules);
        let target = spawn(&mut sim, rules, "BFRT", "Russians", (10, 10));
        let source = spawn(&mut sim, rules, "CAOS", "Russians", (11, 10));
        hit_by(
            &mut sim,
            rules,
            "PsychGasCreate",
            target,
            source,
            600,
            false,
        );
        sim.substrate
            .entities
            .get(target)
            .unwrap()
            .berserk()
            .is_active()
    };

    let Some(denied) = rules_with_affects_owner("no") else {
        return;
    };
    let ares = denied
        .warhead("PsychGasCreate")
        .unwrap()
        .ares_rules()
        .expect("Ares warhead rules are bound");
    assert!(
        !ares.can_affect_house(true, true, true, true),
        "Ares CanTargetHouse would refuse this same-owner target"
    );
    assert!(
        !gassed(&denied),
        "Phobos' Ares patch skips only the later Psychedelic ally check, not CanTargetHouse"
    );

    let Some(allowed) = rules_with_affects_owner("yes") else {
        return;
    };
    let ares = allowed
        .warhead("PsychGasCreate")
        .unwrap()
        .ares_rules()
        .expect("Ares warhead rules are bound");
    assert!(
        ares.can_affect_house(true, true, true, true),
        "AffectsOwner=yes admits the same-owner target"
    );
    assert!(
        gassed(&allowed),
        "AllowBerzerkOnAllies still applies after Ares CanTargetHouse admits the target"
    );
}

/// A computer's War Miner carrying ore and at `ConditionYellow` (half its
/// strength, equal counts), hit by a tank, sends its refinery HELLO and
/// queues Enter. An empty miner, one above yellow and one already in contact
/// with the refinery do not. The first `Dock=` type with a bay wins
/// (vt+0x530 per type), so a nearer GAREFN loses to the NAREFN.
#[test]
fn damaged_computer_miner_heads_for_its_refinery() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let strength = rules.object("HARV").unwrap().strength;
    let retreat = |bales: usize, health: i32, setup: &dyn Fn(&mut Simulation, u64, u64)| {
        let mut sim = arena(&rules);
        let refinery = spawn(&mut sim, &rules, "NAREFN", "Russians", (14, 4));
        let miner = spawn(&mut sim, &rules, "HARV", "Russians", (12, 12));
        let tank = spawn(&mut sim, &rules, "MTNK", "Americans", (12, 14));
        sim.substrate
            .entities
            .health_mut_for_test(miner)
            .unwrap()
            .set_for_test(health);
        sim.substrate.update_miner(miner, |record| {
            record.set_cargo_for_test(vec![
                CargoBale {
                    tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
                    resource_type: ResourceType::Ore,
                    value: 25,
                };
                bales
            ]);
        });
        setup(&mut sim, miner, refinery);
        hit(&mut sim, &rules, miner, tank, 1);
        let contact = sim
            .substrate
            .entities
            .get(miner)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0);
        (queued(&sim, miner) == ENTER, contact == Some(refinery))
    };
    let alone = |_: &mut Simulation, _: u64, _: u64| {};
    assert_eq!(retreat(10, strength / 2, &alone), (true, true));
    assert_eq!(retreat(0, strength / 2, &alone), (false, false));
    assert_eq!(retreat(10, strength - 10, &alone), (false, false));
    let in_contact = |sim: &mut Simulation, miner: u64, refinery: u64| {
        let entity = sim.substrate.entities.get_mut(miner).unwrap();
        entity.seldom.radio_contacts.insert(refinery).unwrap();
    };
    assert_eq!(retreat(10, strength / 2, &in_contact), (false, true));
    let nearer_garefn = |sim: &mut Simulation, _: u64, _: u64| {
        spawn(sim, &rules, "GAREFN", "Russians", (6, 12));
    };
    assert_eq!(retreat(10, strength / 2, &nearer_garefn), (true, true));
}

///Unit ReceiveDamage737C90's virtual+2B8 gate consumes the shared708C30
/// result, including masked divide-by-zero and signed Storage. The original
/// ammo-pip corpus supplies these changed outcomes; the old Storage>0
/// approximation refused a loaded zero-storage miner.
#[test]
#[ignore = "slow; CI runs it"]
fn damaged_miner_retreat_consumes_original_signed_storage_fill() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch;
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/ammo_pips.json");
    let mut checked = 0;
    for storage in ["0", "-1"] {
        let Some(fixture) = retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &IniFile::from_str(&format!("[HARV]\nStorage={storage}\n")),
        ) else {
            return;
        };
        let rules = &fixture.rules;
        for row in native["fill_controls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| {
                row["input"]["type_name"] == "HARV"
                    && row["input"]["configuration"]["Storage"] == storage
            })
        {
            let total = row["arithmetic"]["storage_total"].as_u64().unwrap();
            let mut sim = arena(rules);
            let refinery = spawn(&mut sim, rules, "NAREFN", "Russians", (14, 4));
            let miner = spawn(&mut sim, rules, "HARV", "Russians", (12, 12));
            let tank = spawn(&mut sim, rules, "MTNK", "Americans", (12, 14));
            sim.substrate
                .entities
                .health_mut_for_test(miner)
                .unwrap()
                .set_for_test(rules.object("HARV").unwrap().strength / 2);
            sim.substrate.update_miner(miner, |record| {
                record.set_cargo_for_test(vec![
                    CargoBale {
                        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
                        resource_type: ResourceType::Ore,
                        value: 25
                    };
                    total as usize
                ]);
            });
            hit(&mut sim, rules, miner, tank, 1);
            let positive = row["result"].as_i64().unwrap() > 0;
            assert_eq!(queued(&sim, miner) == ENTER, positive, "{row}");
            assert_eq!(
                sim.substrate
                    .entities
                    .get(miner)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .slot(0)
                    == Some(refinery),
                positive,
                "{row}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 4);
}

/// A vehicle on a cell of the War Factory it is in radio contact with takes
/// no hit unless the hit ignores defences.
#[test]
fn vehicle_inside_its_war_factory_takes_no_hit() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let health_after = |ignore_defenses: bool| {
        let mut sim = arena(&rules);
        let factory = spawn(&mut sim, &rules, "NAWEAP", "Russians", (14, 14));
        let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (10, 10));
        let gi = spawn(&mut sim, &rules, "E1", "Americans", (10, 12));
        let inside = (15, 15);
        assert_eq!(
            sim.substrate.occupancy.first_building_on_layer(
                inside.0,
                inside.1,
                crate::sim::movement::locomotor::MovementLayer::Ground
            ),
            Some(factory)
        );
        let (entity, health) = sim.substrate.entities.get_mut_with_health(rhino).unwrap();
        entity.position.set_rx_for_test(inside.0);
        entity.position.set_ry_for_test(inside.1);
        entity.seldom.radio_contacts.insert(factory).unwrap();
        let before = health.current();
        hit_with(&mut sim, &rules, rhino, gi, 50, ignore_defenses);
        before - sim.substrate.entities.health(rhino).unwrap().current()
    };
    assert_eq!(health_after(false), 0);
    assert!(health_after(true) > 0);
}

/// ReceiveDamage starts the radar combat flash (`TechnoClass+0x174`) with
/// retail `[General] RadarCombatFlashTime=49` for any Object result but 0
/// (`0x00701E6D..0x00701FC8`): a damaging and a killing hit do, a hit that
/// does no damage does not.
#[test]
fn damage_starts_the_radar_combat_flash() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    assert_eq!(
        (
            rules.general.flash_frame_time,
            rules.general.radar_combat_flash_time
        ),
        (7, 49)
    );
    let flash = |damage: i32| {
        let mut sim = arena(&rules);
        let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (10, 10));
        let gi = spawn(&mut sim, &rules, "E1", "Americans", (11, 10));
        let frame = sim.session.binary_frame() as i32;
        hit(&mut sim, &rules, rhino, gi, damage);
        sim.substrate
            .entities
            .get(rhino)
            .map(|rhino| rhino.seldom.radar_combat_flash.remaining(frame))
    };
    assert_eq!(flash(10), Some(49));
    assert_eq!(flash(0), Some(0), "a hit that does no damage");
    assert_eq!(flash(-10), Some(0), "a heal at full health");
    assert_eq!(flash(10_000), Some(49), "a killing hit");
}

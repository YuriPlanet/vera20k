use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::Health;
use serde_json::Value;

fn bits(row: &Value, key: &str) -> NativeF64Bits {
    NativeF64Bits::from_bits(u64::from_str_radix(row[key].as_str().unwrap(), 16).unwrap())
}

#[test]
fn native_health_term_spills_and_retaliation_predicates_preserve_nonfinite_values() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/threat_health.json",
    ))
    .unwrap();
    let rows = corpus["health_terms"].as_array().unwrap();
    assert_eq!(rows.len(), 672);
    for row in rows {
        let health = Health::new(row["current"].as_i64().unwrap() as i32);
        let strength = row["strength"].as_i64().unwrap() as i32;
        let ratio = health.ratio(strength);
        let before_store = ScoreX87::add(
            ScoreX87::mul(ratio, ScoreX87::load_f64(bits(row, "coefficient_bits"))),
            ScoreX87::load_f64(bits(row, "previous_bits")),
        );
        assert_eq!(
            ScoreX87::store_f64_masked_chop(before_store),
            bits(row, "health_spill_bits"),
            "{row}"
        );
        let result = ScoreX87::add(
            ScoreX87::add(
                ScoreX87::mul(
                    ScoreX87::load_i32(row["beyond"].as_i64().unwrap() as i32),
                    ScoreX87::load_f64(bits(row, "distance_coefficient_bits")),
                ),
                spill_threat_double(before_store),
            ),
            load_threat_double(THREAT_SCORE_BASE),
        );
        assert_eq!(
            truncate_score(result),
            row["score"].as_i64().unwrap() as i32,
            "{row}"
        );
    }
    let comparisons = corpus["retaliation_comparisons"].as_array().unwrap();
    assert_eq!(comparisons.len(), 49);
    let mut equal = 0;
    for row in comparisons {
        let (current, attacker) = (
            ScoreX87::load_f64(bits(row, "current_bits")),
            ScoreX87::load_f64(bits(row, "attacker_bits")),
        );
        let refuse = row["refuse"].as_bool().unwrap();
        assert_eq!(
            super::super::combat_targeting::retaliation_score_refuses(current, attacker, false),
            refuse,
            "{row}"
        );
        // Fix Original Gameplay Bugs refuses an equal score too and changes
        // nothing else.
        let is_equal = ScoreX87::compare(
            attacker,
            ScoreX87::load_f64(ScoreX87::store_f64_masked_chop(current)),
        ) == MaskedX87Ordering::Equal;
        equal += usize::from(is_equal);
        assert_eq!(
            super::super::combat_targeting::retaliation_score_refuses(current, attacker, true),
            refuse || is_equal,
            "{row}"
        );
    }
    assert!(equal > 0, "the corpus compares equal scores");
}

#[test]
fn actual_scorer_consumes_live_signed_strength_and_masked_zero_division() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/threat_health.json",
    ))
    .unwrap();
    let mut compared = 0;
    for row in corpus["health_terms"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["previous_bits"] == "0000000000000000" && row["beyond"] == 0)
    {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=SCORER\n1=CANDIDATE\n[SCORER]\nStrength=100\n[CANDIDATE]\nStrength={}\n",
            row["strength"]))).unwrap();
        let mut interner = crate::sim::intern::test_interner();
        let mut entities = EntityStore::new();
        let mut scorer = GameEntity::test_default(1, "SCORER", "Americans", 2, 2);
        scorer.set_type_ref_for_test(interner.intern("SCORER"));
        entities.insert(scorer);
        let mut candidate = GameEntity::test_default(2, "CANDIDATE", "Soviet", 2, 2);
        candidate.set_type_ref_for_test(interner.intern("CANDIDATE"));
        entities.insert(candidate);
        entities
            .health_mut_for_test(2)
            .unwrap()
            .set_for_test(row["current"].as_i64().unwrap() as i32);
        let result = calculate_threat_score(
            &entities,
            1,
            2,
            &rules,
            &interner,
            None,
            None,
            None,
            ThreatCoefficients {
                my_effectiveness: 0.0,
                target_effectiveness: 0.0,
                target_special_threat: 0.0,
                target_strength: f64::from_bits(bits(row, "coefficient_bits").bits()),
                target_distance: -10.0,
            },
            ThreatReference::NullCoord,
            None,
            0,
        )
        .unwrap();
        assert_eq!(
            truncate_score(result),
            row["score"].as_i64().unwrap() as i32,
            "{row}"
        );
        compared += 1;
    }
    assert_eq!(compared, 168);
}

/// The E term subtracts the selected weapon's +B4 leptons over 256, rounded
/// toward zero (`0x0070CF6F..0x0070CF99`), not its range in floored cells.
/// `Range=-1` keeps ReadRange's default (`0x0047463E`), the constructor zero,
/// and `Range=-1.5` is -384 leptons, -1 cell.
#[test]
fn distance_term_reads_the_weapon_range_in_leptons() {
    for (range, score) in [("-1", 100_000), ("-1.5", 99_990)] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=SCORER\n1=CANDIDATE\n\
             [SCORER]\nStrength=100\nPrimary=Gun\n[CANDIDATE]\nStrength=100\n\
             [Gun]\nDamage=1\nRange={range}\nWarhead=HE\n[HE]\nCellSpread=0\n"
        )))
        .unwrap();
        let mut interner = crate::sim::intern::test_interner();
        let mut entities = EntityStore::new();
        let mut scorer = GameEntity::test_default(1, "SCORER", "Americans", 2, 2);
        scorer.set_type_ref_for_test(interner.intern("SCORER"));
        entities.insert(scorer);
        let mut candidate = GameEntity::test_default(2, "CANDIDATE", "Soviet", 2, 2);
        candidate.set_type_ref_for_test(interner.intern("CANDIDATE"));
        entities.insert(candidate);
        let result = calculate_threat_score(
            &entities,
            1,
            2,
            &rules,
            &interner,
            None,
            None,
            None,
            ThreatCoefficients {
                my_effectiveness: 0.0,
                target_effectiveness: 0.0,
                target_special_threat: 0.0,
                target_strength: 0.0,
                target_distance: -10.0,
            },
            ThreatReference::NullCoord,
            None,
            0,
        )
        .unwrap();
        // Zero distance: the score is 100000 + 10 * min(range in cells, 0).
        assert_eq!(truncate_score(result), score, "Range={range}");
    }
}

fn attach_weapon_range_effect(
    entity: &mut GameEntity,
    effects: &[crate::rules::attach_effect::AttachEffectType],
) {
    let Some(effect) = effects.first() else {
        return;
    };
    let list = entity.phobos_attach_effects_mut();
    let _ = list.attach(
        0,
        crate::sim::attach_effect::AttachEffectParams {
            delay: -1,
            ..Default::default()
        },
        effect,
        crate::sim::attach_effect::AttachPolicy::default(),
        None,
        &[],
        Default::default(),
    );
    assert!(list.instance_mut(0).unwrap().initialize_undelayed());
    entity.recalculate_phobos_stat_multipliers(effects);
}

fn tank_threat_scores(
    entities: &EntityStore,
    scorer_id: u64,
    rules: &RuleSet,
    interner: &StringInterner,
) -> [i32; 2] {
    [2, 3].map(|tank| {
        let coefficients = ThreatCoefficients {
            my_effectiveness: 0.0,
            target_effectiveness: 0.0,
            target_special_threat: 0.0,
            target_strength: 0.0,
            target_distance: -10.0,
        };
        let reference = ThreatReference::NullCoord;
        let score = calculate_threat_score(
            entities,
            scorer_id,
            tank,
            rules,
            interner,
            None,
            None,
            None,
            coefficients,
            reference,
            None,
            0,
        );
        truncate_score(score.unwrap())
    })
}

/// The scores a house gives two tanks 5 and 6 cells away. Its gun reaches 7
/// cells and `OccupyWeaponRange=` is 5.
fn garrison_scores_with_effect(phobos: bool, occupied: bool, range_effect: &str) -> [i32; 2] {
    let effect_ini = if range_effect.is_empty() {
        String::new()
    } else {
        format!("[AttachEffectTypes]\n0=RANGE\n[RANGE]\nDuration=-1\n{range_effect}\n")
    };
    let ini = format!(
        "[InfantryTypes]\n0=MAN\n[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=HOUSE\n\
         [CombatDamage]\nOccupyWeaponRange=5\n\
         [HOUSE]\nStrength=100\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=1\n\
         Primary=Gun\n[MAN]\nStrength=100\nOccupier=yes\nOccupyWeapon=Gun\n\
         [TANK]\nStrength=100\n\
         [Gun]\nDamage=1\nRange=7\nWarhead=HE\n[HE]\nCellSpread=0\n{effect_ini}"
    );
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
    rules.set_phobos_for_test(phobos);
    let mut interner = crate::sim::intern::test_interner();
    let mut entities = EntityStore::new();
    let mut house = GameEntity::test_default(1, "HOUSE", "Americans", 10, 10);
    house.set_type_ref_for_test(interner.intern("HOUSE"));
    house.set_category_for_test(crate::map::entities::EntityCategory::Structure);
    if occupied {
        house
            .passenger_role_mut()
            .set_occupants_for_test(vec![4], 0);
    }
    if !range_effect.is_empty() {
        let effects = rules.attach_effect_types().types().to_vec();
        attach_weapon_range_effect(&mut house, &effects);
    }
    entities.insert(house);
    let mut man = GameEntity::test_default(4, "MAN", "Americans", 10, 10);
    man.set_type_ref_for_test(interner.intern("MAN"));
    entities.insert(man);
    for (id, away) in [(2, 5), (3, 6)] {
        let mut tank = GameEntity::test_default(id, "TANK", "Soviet", 10 + away, 10);
        tank.set_type_ref_for_test(interner.intern("TANK"));
        entities.insert(tank);
    }
    tank_threat_scores(&entities, 1, &rules, &interner)
}

fn garrison_scores(phobos: bool, occupied: bool) -> [i32; 2] {
    garrison_scores_with_effect(phobos, occupied, "")
}

/// Phobos (hook at `0x0070CF6F`) measures a garrison's targets against
/// `OccupyWeaponRange=` and not the range of the gun it fires, so the nearer
/// of two tanks in reach scores higher.
#[test]
fn with_phobos_a_garrison_prefers_the_nearer_tank() {
    assert_eq!(garrison_scores(true, true), [100_000, 99_990]);
    assert_eq!(garrison_scores(false, true), [100_000, 100_000]);
    assert_eq!(garrison_scores(true, false), [100_000, 100_000]);
}

#[test]
fn phobos_weapon_range_modifiers_apply_to_threat_score() {
    // The 5-cell gun (and 5-cell OccupyWeaponRange) is doubled to 10 cells by
    // the AttachEffect, bringing the tank 6 cells away inside range.
    assert_eq!(
        garrison_scores_with_effect(true, true, "WeaponRange.Multiplier=2.0"),
        [100_000, 100_000],
        "occupied building's OccupyWeaponRange base is modified"
    );
    let ini = "[VehicleTypes]\n0=SCORER\n1=TANK\n\
               [SCORER]\nStrength=100\nPrimary=Gun\n[TANK]\nStrength=100\n\
               [Gun]\nDamage=1\nRange=5\nWarhead=HE\n[HE]\nCellSpread=0\n\
               [AttachEffectTypes]\n0=RANGE\n[RANGE]\nDuration=-1\nWeaponRange.ExtraRange=1\n";
    let mut rules = RuleSet::from_ini(&IniFile::from_str(ini)).unwrap();
    rules.set_phobos_for_test(true);
    let effects = rules.attach_effect_types().types().to_vec();
    let mut interner = crate::sim::intern::test_interner();
    let mut entities = EntityStore::new();
    let mut scorer = GameEntity::test_default(1, "SCORER", "Americans", 10, 10);
    scorer.set_type_ref_for_test(interner.intern("SCORER"));
    attach_weapon_range_effect(&mut scorer, &effects);
    entities.insert(scorer);
    for (id, away) in [(2, 5), (3, 6)] {
        let mut tank = GameEntity::test_default(id, "TANK", "Soviet", 10 + away, 10);
        tank.set_type_ref_for_test(interner.intern("TANK"));
        entities.insert(tank);
    }
    assert_eq!(
        tank_threat_scores(&entities, 1, &rules, &interner),
        [100_000, 100_000],
        "ordinary unit's weapon range is modified"
    );
}

/// A manned civilian building picks between a tank five cells off and a slightly
/// damaged one a cell farther: with Phobos the cell weighs more, without it
/// both are within the range of a G.I.'s gun and the damage decides.
#[test]
fn with_phobos_a_manned_building_shoots_at_the_nearer_tank() {
    let Some(mut retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for phobos in [true, false] {
        retail.rules.set_phobos_for_test(phobos);
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 64);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        let mut put = |kind, house, x, y| sim.spawn_object(kind, house, x, y, 64, rules).unwrap();
        let house = put("CACHIG05", "Russians", 16, 16);
        let man = put("E1", "Russians", 12, 16);
        let near = put("MTNK", "Americans", 23, 18);
        let far = put("MTNK", "Americans", 24, 18);
        let entities = &mut sim.substrate.entities;
        entities.health_mut_for_test(far).unwrap().set_for_test(295);
        let _ = sim.techno_limbo_with_rules(man, rules);
        let building = sim.substrate.entities.get_mut(house).unwrap();
        building
            .passenger_role_mut()
            .set_occupants_for_test(vec![man], 0);
        let mission = crate::sim::combat::threat_range::ScanMission::Guard;
        let pick = sim
            .greatest_threat_represented_with_bridge_state(rules, None, house, mission, None)
            .and_then(crate::sim::combat::TargetKind::object_id);
        assert_eq!(
            pick,
            Some(if phobos { near } else { far }),
            "Phobos {phobos}"
        );
    }
}

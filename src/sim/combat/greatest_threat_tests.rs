use super::*;

use crate::rules::ini_parser::IniFile;
use crate::sim::combat::combat_weapon::attacker_facts;

use crate::sim::combat::threat_posed::live_threat_posed;
use crate::sim::intern::test_interner;

/// Pre-resolved `AskerAllies` answers exact alliance queries for arbitrary
/// house counts without fixed-size cache overflow.
#[test]
fn asker_allies_answers_exact_alliances_across_many_houses() {
    let mut interner = test_interner();
    let owners: Vec<_> = (0..32)
        .map(|index| interner.intern(&format!("House{index}")))
        .collect();
    let allies: std::collections::BTreeSet<String> = (0..32)
        .filter(|index| index % 3 == 0)
        .map(|index| format!("HOUSE{index}"))
        .collect();
    let alliances = HouseAlliances::new(crate::map::houses::HouseAllianceMap::from([(
        "HOUSE0".to_owned(),
        allies,
    )]));
    let row = alliances.asker_allies(&interner, owners[0]);
    for (index, &owner) in owners.iter().enumerate() {
        assert_eq!(row.is_allied(owner), index == 0 || index % 3 == 0);
    }
}

/// A Hunt's flat walk loads and scores only the objects its id and owner
/// gates pass ([`flat_walk_admits`]): 300 of the hunter's own conscripts
/// leave a one-object list, too short to score side by side, and the
/// enemy tank is still the pick.
#[test]
fn a_hunt_walk_scores_only_what_its_owner_gates_pass() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 64);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let rhino = sim
        .spawn_object("HTNK", "Russians", 18, 16, 64, rules)
        .expect("rhino");
    let tank = sim
        .spawn_object("MTNK", "Americans", 16, 16, 64, rules)
        .expect("tank");
    for index in 0..300u16 {
        sim.spawn_object(
            "E2",
            "Russians",
            20 + index % 30,
            30 + index / 30,
            64,
            rules,
        )
        .expect("conscript");
    }
    let walks = FLAT_WALKS_SIDE_BY_SIDE.get();
    let pick = sim
        .greatest_threat_represented_with_bridge_state(
            rules,
            None,
            rhino,
            crate::sim::combat::threat_range::ScanMission::Hunt,
            None,
        )
        .and_then(crate::sim::combat::TargetKind::object_id);
    assert_eq!(pick, Some(tank));
    assert_eq!(
        FLAT_WALKS_SIDE_BY_SIDE.get(),
        walks,
        "the walk scored the conscripts"
    );
}

#[test]
fn occupied_scan_bound_matches_original_override_slice() {
    super::super::garrison_oracle_tests::for_each_native_case(
        |case, scanner, object, entities, rules, interner| {
            let previous = case["input"]["previous_ring"].as_i64().unwrap() as i32;
            assert_eq!(
                i64::from(scan_radius_cells(
                    scanner,
                    object,
                    rules,
                    ScanRange::Hard(previous * 256),
                    0,
                    entities,
                    interner,
                )),
                case["ring_bound_cells"].as_i64().unwrap(),
                "{}",
                case["input"]["name"],
            );
        },
    );
}

/// Executes the bound selected by the native Greatest_Threat interior
/// slice, with supplied type/weapon/cargo state. This corpus does not
/// execute the later cell walk or the occupied-building override.
#[test]
fn scan_bound_matches_original_weapon_selection_slice() {
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    use serde_json::Value;

    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/threat_scan_bound.json",
    ))
    .unwrap();
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 65);
    // The corpus supplies runtime leptons, not authored INI values.
    // ReadRange treats exactly -1 cell as "retain default"; a half-lepton
    // lower value avoids that sentinel and still truncates to raw -256.
    let cells = |leptons: &Value| {
        let raw = leptons.as_i64().unwrap();
        if raw == -256 {
            -256.5 / 256.0
        } else {
            raw as f64 / 256.0
        }
    };
    let enabled = |value: &Value| {
        value
            .as_bool()
            .unwrap_or_else(|| value.as_i64().unwrap() != 0)
    };
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let mut infantry = String::new();
        let mut vehicles = String::from("0=TRN\n");
        let mut sections = String::new();
        let mut expected_weapon_ranges = Vec::new();
        let mut weapons = |owner: &str, spec: &Value, turreted: bool| {
            let mut keys = String::new();
            for (slot, key) in [
                ("slot0", if turreted { "Weapon1" } else { "Primary" }),
                ("slot1", if turreted { "Weapon2" } else { "Secondary" }),
                ("slot2", "Weapon3"),
                (
                    "elite_slot0",
                    if turreted {
                        "EliteWeapon1"
                    } else {
                        "ElitePrimary"
                    },
                ),
                (
                    "elite_slot1",
                    if turreted {
                        "EliteWeapon2"
                    } else {
                        "EliteSecondary"
                    },
                ),
                ("elite_slot2", "EliteWeapon3"),
            ] {
                // Non-turreted types expose only Primary/Secondary. Their
                // supplied third native slot is deliberately not consulted.
                if !turreted && matches!(slot, "slot2" | "elite_slot2") {
                    continue;
                }
                if spec[slot].is_number() {
                    expected_weapon_ranges.push((
                        format!("{owner}{slot}"),
                        spec[slot].as_i64().unwrap() as i32,
                    ));
                    keys += &format!("{key}={owner}{slot}\n");
                    sections += &format!(
                        "[{owner}{slot}]\nDamage=10\nWarhead=WH\nRange={}\n",
                        cells(&spec[slot]),
                    );
                }
            }
            keys
        };
        let turret_count = input["turret_count"].as_i64().unwrap();
        let transport_weapons = weapons("TRN", &input["weapons"], turret_count > 0);
        let open_topped = enabled(&input["open_topped"]);
        let mut types = format!(
            "[TRN]\nStrength=100\nTurretCount={turret_count}\nWeaponCount=3\n\
             OpenTopped={open_topped}\nIsGattling={}\nUnderwater={}\nOrganic={}\n\
             SelfHealing={}\nGuardRange={}\nAirRangeBonus={}\n{transport_weapons}",
            enabled(&input["is_gattling"]),
            enabled(&input["underwater"]),
            enabled(&input["organic"]),
            enabled(&input["self_healing"]),
            cells(&input["guard_range"]),
            cells(&input["air_range_bonus"]),
        );
        let riders = input["passengers"].as_array().unwrap();
        for (index, rider) in riders.iter().enumerate() {
            let kind = format!("P{index}");
            let turret_count = rider["turret_count"].as_i64().unwrap();
            let keys = weapons(&kind, rider, turret_count > 0);
            if rider["class"] == "unit" {
                vehicles += &format!("{}={kind}\n", index + 1);
            } else {
                infantry += &format!("{index}={kind}\n");
            }
            types += &format!(
                "[{kind}]\nStrength=100\nTurretCount={turret_count}\nWeaponCount=3\n{keys}"
            );
        }
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[InfantryTypes]\n{infantry}[VehicleTypes]\n{vehicles}{types}{sections}\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )))
        .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        for (weapon, expected) in expected_weapon_ranges {
            assert_eq!(
                rules
                    .weapon(&weapon)
                    .unwrap_or_else(|| panic!("{name}: missing supplied weapon {weapon}"))
                    .range_leptons,
                expected,
                "{name}: supplied {weapon} runtime range",
            );
        }
        let object = rules.object("TRN").unwrap();
        for (field, parsed) in [
            ("guard_range", object.guard_range),
            ("air_range_bonus", object.air_range_bonus),
        ] {
            assert_eq!(
                parsed.map_or(0, |range| range.to_bits() >> 8),
                input[field].as_i64().unwrap() as i32,
                "{name}: supplied {field} runtime range",
            );
        }
        let configure = |entity: &mut GameEntity, spec: &Value| {
            entity
                .veterancy
                .set_rank_for_test((spec["veterancy"].as_f64().unwrap() * 100.0) as u16);
            entity
                .set_gunner_selection_for_test(spec["current_weapon"].as_i64().unwrap() as i32, -1);
        };
        let mut entities = EntityStore::new();
        let mut cargo = PassengerCargo::new(5, 100.0);
        for (index, rider) in riders.iter().enumerate().rev() {
            let id = 10 + index as u64;
            let category = if rider["class"] == "unit" {
                EntityCategory::Unit
            } else {
                EntityCategory::Infantry
            };
            let mut passenger = GameEntity::test_default_of_category(
                id,
                &format!("P{index}"),
                "Test",
                0,
                0,
                category,
            );
            configure(&mut passenger, rider);
            passenger.set_passenger_role_for_test(PassengerRole::inside_for_test(1, open_topped));
            entities.insert(passenger);
            cargo.board_forced_chain(&[(id, 1.0)]);
        }
        let mut scanner = GameEntity::test_default(1, "TRN", "Test", 0, 0);
        configure(&mut scanner, input);
        scanner.set_passenger_role_for_test(PassengerRole::transport(cargo));
        let interner = test_interner();
        // The oracle row's walk bound must come from the owner that answers
        // GetGuardRange's weapon fallback, not a copy of its wider-of-two.
        let stock_range = crate::sim::combat::threat_range::stock_guard_weapon_range(
            &scanner, object, &entities, &rules, &interner,
        );
        let range = match input["threat_range"].as_i64().unwrap() {
            0 => ScanRange::CanFireAt,
            leptons => ScanRange::Hard(leptons as i32),
        };
        assert_eq!(
            i64::from(scan_radius_cells(
                &scanner,
                object,
                &rules,
                range,
                stock_range,
                &entities,
                &interner,
            )),
            row["ring_bound_cells"].as_i64().unwrap(),
            "{name}",
        );
    }
}

/// Supplied gunner state through SetGunnerWeapon, then the production
/// Guard scanner: a slot beyond 0/1 can reach a target their ring bound
/// would never visit. Candidate acceptance still uses the selected weapon.
#[test]
fn guarding_ifv_scans_to_its_selected_gunners_range() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=FV\n1=TARGET\n\
         [FV]\nStrength=200\nArmor=light\nTurretCount=4\nWeaponCount=3\n\
         Weapon1=SHORT\nWeapon2=MEDIUM\nWeapon3=LONG\n\
         [TARGET]\nStrength=200\nArmor=heavy\nPrimary=SHORT\nThreatPosed=10\n\
         [WeaponTypes]\n0=SHORT\n1=MEDIUM\n2=LONG\n\
         [SHORT]\nRange=4\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
         [MEDIUM]\nRange=6\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
         [LONG]\nRange=12\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
         [SHOT]\nInviso=yes\nAG=yes\nAA=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let object = rules.object("FV").unwrap();
    assert!(object.guard_range.is_none());
    for (slot, distance, expected) in [(2, 9, true), (0, 9, false), (2, 13, false)] {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let ifv = sim
            .spawn_object("FV", "Americans", 10, 16, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("TARGET", "Russians", 10 + distance, 16, 0, &rules)
            .unwrap();
        // The player has seen the enemy: the campaign scan gate needs +0x41B.
        crate::sim::arena_fixture::discover(&mut sim, target);
        sim.substrate
            .entities
            .get_mut(ifv)
            .unwrap()
            .set_gunner_weapon(slot, object, rules.ares());
        let pick = crate::sim::world::greatest_threat_represented(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.bombs,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            None,
            ifv,
            super::super::ScanMission::Guard,
            None,
        )
        .and_then(super::super::TargetKind::object_id);
        assert_eq!(
            pick,
            expected.then_some(target),
            "gunner slot {slot}, target {distance} cells away",
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(ifv)
                .unwrap()
                .current_weapon_number(),
            slot,
            "the scan only reads gunner selection",
        );
    }
}

/// Phobos `0x6F90DE` replaces the zero-radius walk fallback with
/// `GetMultiWeaponRange` whenever `MultiWeapon` is on, without the
/// `!IsGattling` guard its `GetGuardRange` hook has. A gattling MultiWeapon
/// scanner must therefore bound its walk by the widest selectable slot
/// (`SelectCount=3`, range 10) rather than stock slots 0/1 (range 6).
#[test]
fn gattling_multi_weapon_scan_bound_uses_multi_weapon_range() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=GATT\n\
         [GATT]\nStrength=100\nIsGattling=yes\nMultiWeapon=yes\nWeaponCount=4\n\
         MultiWeapon.SelectCount=3\nWeapon1=SHORT\nWeapon2=MEDIUM\nWeapon3=LONG\nWeapon4=TINY\n\
         [WeaponTypes]\n0=SHORT\n1=MEDIUM\n2=LONG\n3=TINY\n\
         [SHORT]\nRange=4\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
         [MEDIUM]\nRange=6\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
         [LONG]\nRange=10\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
         [TINY]\nRange=2\nDamage=10\nROF=20\nProjectile=SHOT\nWarhead=AP\n\
         [SHOT]\nInviso=yes\nAG=yes\nAA=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let object = rules.object("GATT").unwrap();
    assert!(object.is_gattling && object.multi_weapon);
    let scanner = GameEntity::test_default(1, "GATT", "Test", 0, 0);
    let entities = EntityStore::new();
    let interner = test_interner();
    assert_eq!(
        crate::sim::combat::threat_range::multi_weapon_range(
            &scanner, object, &entities, &rules, &interner,
        ),
        10 * 256,
        "GetMultiWeaponRange covers selectable slots 0..3"
    );
    assert_eq!(
        crate::sim::combat::threat_range::guard_weapon_range(
            &scanner, object, &entities, &rules, &interner,
        ),
        6 * 256,
        "GetGuardRange's Phobos hook keeps its !IsGattling guard"
    );
    assert_eq!(
        scan_radius_cells(
            &scanner,
            object,
            &rules,
            ScanRange::CanFireAt,
            6 * 256,
            &entities,
            &interner,
        ),
        11,
        "the 0x6F90DE walk bound takes range 10 plus the one-cell ring"
    );
}

/// Phobos `0x6F8C9D` captures EvaluateCell's `SelectWeapon(cell)` index and
/// makes `0x6F8CE3`/`0x6F8DD2` read that slot's warhead and range. A computer
/// scanner whose primary cannot damage walls must see an enemy wall through
/// its wall-capable secondary.
#[test]
fn phobos_wall_threat_uses_the_selected_secondary_weapon() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [CombatDamage]\nAllowWeaponSelectAgainstWalls=yes\n\
         [VehicleTypes]\n0=SCAN\n\
         [SCAN]\nStrength=100\nSpeedType=Track\nSpeed=5\nPrimary=W0\nSecondary=W1\n\
         [WeaponTypes]\n0=W0\n1=W1\n\
         [W0]\nRange=10\nDamage=10\nROF=20\nProjectile=P\nWarhead=WH0\n\
         [W1]\nRange=10\nDamage=10\nROF=20\nProjectile=P\nWarhead=WH1\n\
         [Warheads]\n0=WH0\n1=WH1\n\
         [WH0]\nWall=no\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WH1]\nWall=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Projectiles]\n0=P\n[P]\nAG=yes\nAA=no\n\
         [OverlayTypes]\n0=WALL\n[WALL]\nWall=yes\nLand=Clear\nNoUseTileLandType=no\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let scanner = sim
        .spawn_object("SCAN", "Russians", 10, 16, 0, &rules)
        .expect("scanner spawns");
    let americans = sim.intern("Americans");
    {
        let grid = sim.map.overlay_grid.as_mut().unwrap();
        grid.place_overlay(14, 16, 0, 0);
        grid.cell_mut_for_test(14, 16).wall_owner = Some(americans);
    }
    let pick = crate::sim::world::greatest_threat_represented(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.bombs,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &rules,
        Some(rules.overlay_registry()),
        scanner,
        super::super::ScanMission::Guard,
        None,
    );
    assert_eq!(
        pick,
        Some(crate::sim::combat::TargetKind::Cell(14, 16)),
        "Phobos 0x6F8C9D threat evaluation uses WH1 from the secondary slot"
    );
}

#[test]
fn air_prepass_mask_uses_resolved_ifv_slot_elite_fallback_and_gattling_pair() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=FV\n1=GATT\n\
         [FV]\nTurretCount=4\nWeaponCount=3\nWeapon1=GROUND\nWeapon2=AIR\nWeapon3=GROUND\nEliteWeapon3=AIR\n\
         [GATT]\nTurretCount=1\nIsGattling=yes\nWeaponCount=3\nWeapon1=GROUND\nWeapon2=AIR\nWeapon3=GROUND\n\
         [WeaponTypes]\n0=GROUND\n1=AIR\n[GROUND]\nProjectile=AG\n[AIR]\nProjectile=AA\n\
         [AG]\nAG=yes\nAA=no\n[AA]\nAG=yes\nAA=yes\n"
    )).unwrap();
    for (kind, slot, veterancy, expected) in [
        ("FV", 0, 0, false),
        ("FV", 1, 0, true),
        ("FV", 2, 0, false),
        ("FV", 2, 200, true),
        ("FV", 0, 200, false),
        ("GATT", 2, 0, true),
    ] {
        let obj = rules.object(kind).unwrap();
        let mut entity = GameEntity::test_default(1, kind, "Americans", 5, 5);
        entity.veterancy.set_rank_for_test(veterancy);
        entity.set_gunner_selection_for_test(slot, -1);
        let entities = EntityStore::new();
        let interner = test_interner();
        assert_eq!(
            passive_scan_class_bits(
                &rules,
                obj,
                attacker_facts(&entity, crate::sim::mission::MissionCom::default(), obj),
                |index| { get_weapon(&entity, obj, index, &entities, &rules, &interner) }
            ) & 4
                != 0,
            expected,
            "{kind} slot{slot} veterancy{veterancy}"
        );
    }
}

/// Original708B40 reads the installed tank's type threat when the
/// building is empty. Building+2E4 is the reciprocal tank-bunker link.
/// Executed branches: spatial_oracle/base_defense_response.json.
#[test]
fn native_base_response_threat_uses_the_empty_bunkers_installed_tank() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BUNKER\n[VehicleTypes]\n0=TANK\n\
         [BUNKER]\nStrength=100\nThreatPosed=31\n\
         [TANK]\nStrength=100\nThreatPosed=7\n",
    ))
    .unwrap();
    let mut building =
        GameEntity::test_default_of_category(1, "BUNKER", "Owner", 5, 5, EntityCategory::Structure);
    building.bunker.set_bunker_occupant_for_test(Some(2));
    let tank = GameEntity::test_default(2, "TANK", "Owner", 5, 5);
    let mut entities = EntityStore::new();
    entities.insert(building);
    entities.insert(tank);
    assert_eq!(
        live_threat_posed(
            entities.get(1).unwrap(),
            rules.object("BUNKER"),
            &entities,
            &rules,
            &test_interner(),
        ),
        7,
    );
}

#[test]
fn vhp_scan_matches_original_integer_slices() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/vhp_scan.json",
    ))
    .unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 498);
    for row in rows {
        let mode = match row["mode"].as_i64().unwrap() {
            0 => VhpScan::None,
            1 => VhpScan::Normal,
            2 => VhpScan::Strong,
            _ => unreachable!(),
        };
        let integer = |key: &str| row[key].as_i64().unwrap() as i32;
        let optional = |key: &str| row[key].as_i64().map(|value| value as i32);
        if let Some(bits) = row["float_score_bits"].as_str() {
            let native = crate::util::native_x87::NativeF64Bits::from_bits(
                u64::from_str_radix(bits, 16).unwrap(),
            );
            let score = ScoreX87::load_f64(native);
            assert_eq!(truncate_score(score), integer("score"), "{row}");
        }
        let rejected = rejects_vhp_candidate(mode, integer("estimated"));
        assert_eq!(rejected, row["early_rejected"].as_bool().unwrap(), "{row}");
        let score = adjust_vhp_score(
            mode,
            integer("estimated"),
            integer("strength"),
            integer("score"),
        );
        assert_eq!(score, integer("adjusted"), "{row}");
        assert_eq!(finish_score(score), optional("score_accepted"), "{row}");
        assert_eq!(
            if rejected { None } else { finish_score(score) },
            optional("combined"),
            "{row}"
        );
    }
}

/// A guarding scanner at (10,10) with `GuardRange=5` — a five-cell walk, so
/// the band returns sit on rings 1 (`radius/4`) and 2 (`radius/2`) — beside a
/// weak enemy on ring 1 and a `SpecialThreatValue=1` one on ring 4. Answers
/// what the Guard-mask scan picks with `[General]` holding `general`. The
/// coefficient defaults are retail's, so a candidate's score is its base plus
/// the `SpecialThreatValue` term: 100000 against 100200.
fn band_early_return_pick(general: &str) -> (Option<u64>, u64, u64) {
    band_pick(general, (11, 10))
}

/// [`band_early_return_pick`] with the weak enemy on `near` instead of ring 1,
/// so a test can leave the `radius/4` ring empty and meet the `radius/2`
/// compare alone.
fn band_pick(general: &str, near: (u16, u16)) -> (Option<u64>, u64, u64) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n\
         MyEffectivenessCoefficientDefault=200\n\
         TargetEffectivenessCoefficientDefault=-200\n\
         TargetSpecialThreatCoefficientDefault=200\n\
         TargetStrengthCoefficientDefault=-200\n\
         TargetDistanceCoefficientDefault=-10\n\
         {general}\
         [VehicleTypes]\n0=GUARD\n1=NEAR\n2=FAR\n\
         [GUARD]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSight=10\nGuardRange=5\n\
         Primary=Gun\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [NEAR]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSight=6\nThreatPosed=1\n\
         SpeedType=Track\nMovementZone=Normal\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [FAR]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSight=6\nThreatPosed=1\n\
         SpecialThreatValue=1\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
         [WeaponTypes]\n0=Gun\n\
         [Gun]\nDamage=25\nROF=30\nRange=8\nProjectile=Shell\nSpeed=100\nWarhead=AP\n\
         [Shell]\nInviso=yes\n\
         [Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let scanner = sim
        .spawn_object("GUARD", "Americans", 10, 10, 0, &rules)
        .expect("scanner");
    let near = sim
        .spawn_object("NEAR", "Russians", near.0, near.1, 0, &rules)
        .expect("near enemy");
    let far = sim
        .spawn_object("FAR", "Russians", 14, 10, 0, &rules)
        .expect("far enemy");
    // The player has seen them: the campaign scan gate needs +0x41B.
    crate::sim::arena_fixture::discover(&mut sim, near);
    crate::sim::arena_fixture::discover(&mut sim, far);
    let frame = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(
            scanner,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            frame,
        )
        .expect("guard mission");
    let pick = crate::sim::world::greatest_threat_represented(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.bombs,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &rules,
        None,
        scanner,
        super::super::ScanMission::Guard,
        None,
    )
    .and_then(super::super::TargetKind::object_id);
    (pick, near, far)
}

/// gamemd returns from the ring walk as soon as it holds a candidate on the
/// `radius/4` or `radius/2` ring (`0x006F9AFF` / `0x006F9B0A` jump to
/// `0x006F9B49`). So the adjacent enemy ends the walk before the scanner ever
/// reaches the higher-scored one four cells out.
#[test]
fn a_guard_scan_stops_at_the_band_ring_over_a_farther_threat() {
    let (pick, near, _far) = band_early_return_pick("");
    assert_eq!(pick, Some(near), "the band return keeps the ring-1 enemy");
}

/// Phobos `[General] DisableOveroptimizationInTargeting=yes`
/// (`Hooks.Targeting.cpp:88-92`) hooks `0x006F9AF4`, length 6, and resumes at
/// `0x006F9B1B`: both band compares are skipped, so the walk reaches ring 4 and
/// the `SpecialThreatValue` enemy outranks the adjacent one.
#[test]
fn disabling_the_targeting_overoptimization_walks_past_the_band_ring() {
    let (pick, _near, far) = band_early_return_pick("DisableOveroptimizationInTargeting=yes\n");
    assert_eq!(
        pick,
        Some(far),
        "the whole walk runs, so the greater threat wins"
    );
}

/// The second compare (`0x006F9B01..0x006F9B0A`, `JZ 0x006F9B49`) ends the walk
/// on its own: with nothing on `radius/4`, the enemy on `radius/2` — ring 2 of
/// this five-cell scan — still stops it before the ring-4 threat. Phobos' switch
/// takes that compare away with the first.
#[test]
fn a_guard_scan_also_stops_at_the_half_ring() {
    let (pick, near, _far) = band_pick("", (12, 10));
    assert_eq!(pick, Some(near), "the radius/2 band keeps the ring-2 enemy");

    let (pick, _near, far) = band_pick("DisableOveroptimizationInTargeting=yes\n", (12, 10));
    assert_eq!(
        pick,
        Some(far),
        "the whole walk runs, so the greater threat wins"
    );
}

/// The scan reuses one scanner-as-target fact set across its candidates.
/// Phobos' `CanTarget.MinHealth` reads that scanner's live health, so the
/// reused facts must match the per-candidate fallback's health answer: a
/// wounded scanner makes a candidate with three weapons skip its 100%-health
/// first slot for the lower-damage slot.
#[test]
fn scanner_health_gates_candidate_multi_weapon_in_reused_threat_facts() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=SCANNER\n1=GUNNER\n\
         [SCANNER]\nStrength=100\nArmor=none\n\
         [GUNNER]\nStrength=100\nMultiWeapon=yes\nWeaponCount=3\nMultiWeapon.SelectCount=3\n\
         Weapon1=HIGH\nWeapon2=LOW\nWeapon3=LOW\n\
         [WeaponTypes]\n0=HIGH\n1=LOW\n\
         [Warheads]\n0=WH100\n1=WH50\n\
         [Projectiles]\n0=P\n\
         [HIGH]\nDamage=10\nRange=10\nWarhead=WH100\nProjectile=P\nCanTarget.MinHealth=1.0\n\
         [LOW]\nDamage=10\nRange=10\nWarhead=WH50\nProjectile=P\n\
         [WH100]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WH50]\nVerses=50%,50%,50%,50%,50%,50%,50%,50%,50%,50%,50%\n\
         [P]\nAG=yes\nAA=yes\n",
    ))
    .unwrap();
    let mut interner = test_interner();
    let mut entities = EntityStore::new();
    let mut scanner = GameEntity::test_default(1, "SCANNER", "Americans", 2, 2);
    scanner.set_type_ref_for_test(interner.intern("SCANNER"));
    entities.insert(scanner);
    entities.health_mut_for_test(1).unwrap().set_for_test(25);
    let mut gunner = GameEntity::test_default(2, "GUNNER", "Soviet", 2, 2);
    gunner.set_type_ref_for_test(interner.intern("GUNNER"));
    entities.insert(gunner);
    let houses = crate::sim::houses::Houses::default();
    let bombs = crate::sim::bomb::BombList::default();
    let world = WeaponSelectionWorld {
        houses: &houses,
        bombs: &bombs,
        occupancy: None,
    };
    let scanner = entities.get(1).unwrap();
    let candidate = entities.get(2).unwrap();
    let scanner_weapon = scanner_threat_target_facts(
        &entities,
        scanner,
        entities.status(1).unwrap_or_default(),
        rules.object("SCANNER").unwrap(),
        None,
        0,
        &rules,
        &interner,
    );
    let pair = ThreatPair {
        frame: 0,
        scorer: scanner,
        scorer_status: entities.status(1).unwrap_or_default(),
        scorer_type: rules.object("SCANNER").unwrap(),
        scorer_coords: DriveCoord { x: 0, y: 0, z: 0 },
        candidate,
        candidate_health: crate::sim::combat::Health::new(100),
        candidate_mission: crate::sim::mission::MissionCom::default(),
        candidate_slot: None,
        candidate_type: rules.object("GUNNER").unwrap(),
        candidate_coords: DriveCoord { x: 0, y: 0, z: 0 },
        candidate_allies_scorer: false,
    };
    let coefficients = ThreatCoefficients {
        my_effectiveness: 0.0,
        target_effectiveness: 1.0,
        target_special_threat: 0.0,
        target_strength: 0.0,
        target_distance: 0.0,
    };
    let reused = threat_score(
        &pair,
        None,
        Some(scanner_weapon),
        &entities,
        &rules,
        &interner,
        None,
        None,
        Some(&world),
        coefficients,
        ThreatReference::NullCoord,
        None,
    );
    let fallback = threat_score(
        &pair,
        None,
        None,
        &entities,
        &rules,
        &interner,
        None,
        None,
        Some(&world),
        coefficients,
        ThreatReference::NullCoord,
        None,
    );
    assert_eq!(reused, fallback);
}

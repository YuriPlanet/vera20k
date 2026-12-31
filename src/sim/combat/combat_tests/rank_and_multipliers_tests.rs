//! Experience, rank abilities and damage multipliers on the fire path: elite
//! ROF and firepower, bunker and garrison multipliers, kill credit and rearm
//! frames.

use super::*;

/// An elite Grizzly with the stock `ROF,FIREPOWER` grants fires through the
/// production path with `ftol(65 * VeteranCombat 1.1) = 71` damage
/// (`Fire_At @ 0x006FE3C8`) and reloads in `ftol((50 + jitter) * VeteranROF
/// 0.6)` — 30 or 31 frames (`GetROF @ 0x006FD136`); a rookie of the same type
/// keeps 65 and 50..=52.
#[test]
fn gsi_08_05_elite_rof_and_firepower_abilities_reach_the_fire_path() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n1=HTNK\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=105mm\nVeteranAbilities=STRONGER,FIREPOWER,ROF\nEliteAbilities=SELF_HEAL,FASTER\n\
         [HTNK]\nStrength=400\nArmor=heavy\nSpeed=4\nCost=900\nPrimary=105mm\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [General]\nVeteranCombat=1.1\nVeteranROF=0.6\n",
    ))
    .expect("elite-ability fixture parses");

    // (damage dealt, reload the shot armed)
    let fire_once = |elite: bool| -> (i32, u16) {
        let mut store = EntityStore::new();
        let mut firer = make_entity_owned(1, "MTNK", 5, 5, 300, "Soviet");
        if elite {
            firer.veterancy.set_elite();
        }
        insert_live(&mut store, firer);
        let _ = test_intern("HTNK");
        insert_live(
            &mut store,
            make_entity_owned(2, "HTNK", 8, 5, 400, "Americans"),
        );
        let mut interner = test_interner();
        install_entity_attack_target_for_test(&mut store, 1, 2);
        align_attackers_to_targets(&mut store);
        tick(
            &mut store,
            &rules,
            &mut interner,
            0,
            &mut SimRng::new(0x475A_5A4C),
        );
        let dealt = 400 - store.health(2).expect("target").current();
        let reload = store
            .rearm_timer(1)
            .map(|timer| timer.duration() as u16)
            .expect("the shot armed a reload");
        (dealt, reload)
    };

    let (rookie_damage, rookie_rof) = fire_once(false);
    assert_eq!(rookie_damage, 65);
    assert!(
        (50..=52).contains(&rookie_rof),
        "rookie reload {rookie_rof}"
    );
    let (elite_damage, elite_rof) = fire_once(true);
    assert_eq!(elite_damage, 71, "ftol(65 * 1.1)");
    assert!((30..=31).contains(&elite_rof), "elite reload {elite_rof}");
}

/// An `IsSonic=` weapon's shot carries no damage: `Fire_At` zeroes it
/// (`0x006FE306..0x006FE32A`) and the Sonic wave hurts instead (its
/// `AmbientDamage=`). Before, the Dolphin's shot also hit for its `Damage=4`.
#[test]
fn gsi_08_05_a_sonic_shot_carries_no_damage() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=DLPH\n1=TARGET\n\n\
         [DLPH]\nStrength=200\nArmor=light\nSpeed=8\nPrimary=SonicZap\n\n\
         [TARGET]\nStrength=100\nArmor=wood\n\n\
         [SonicZap]\nDamage=4\nAmbientDamage=10\nROF=20\nRange=6\nWarhead=SonicWH\nIsSonic=yes\n\n\
         [SonicWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    ))
    .expect("Sonic fixture parses");
    let mut store = EntityStore::new();
    insert_live(
        &mut store,
        make_entity_owned(1, "DLPH", 5, 5, 200, "Soviet"),
    );
    let _ = test_intern("TARGET");
    insert_live(
        &mut store,
        make_entity_owned(2, "TARGET", 8, 5, 100, "Americans"),
    );
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    align_attackers_to_targets(&mut store);
    let result = tick(
        &mut store,
        &rules,
        &mut interner,
        0,
        &mut SimRng::new(0x475A_5A4C),
    );
    assert_eq!(
        result.consequences.fire_events().len(),
        1,
        "the Dolphin fired"
    );
    assert_eq!(store.health(2).expect("target").current(), 100);
}

/// A garrison's kill promotes an occupant, never the building. A BuildingType
/// is untrainable by default (constructor `0x0045E42E`), so `Record_The_Kill`
/// takes its occupied-building arm (`0x00702F98..0x00702FEA`) and pays the
/// occupant at the building's fire index. FireAt has already moved that
/// index past the shooter (`0x006FF031..0x006FF085`) when the shot kills, so
/// with two GIs inside the one next in line is paid for the shooter's kill.
#[test]
fn gsi_08_12_a_garrison_kill_pays_the_occupant_next_in_line() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[InfantryTypes]\n0=E1\n1=E2\n\n\
[VehicleTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=CAGAS\n\n\
[General]\nVeteranRatio=3.0\nVeteranCap=2\n\n\
[CAGAS]\nStrength=800\nArmor=wood\nCost=500\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=5\n\n\
[E1]\nStrength=125\nArmor=flak\nSpeed=4\nCost=200\nPrimary=M60\nOccupyWeapon=M60\n\n\
[E2]\nStrength=1\nArmor=flak\nSpeed=4\nCost=300\n\n\
[M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\n\
[SA]\nVerses=100%,100%,100%,90%,70%,25%,100%,25%,25%,0%,0%\n",
    ))
    .expect("garrison kill fixture parses");
    assert!(!rules.object("CAGAS").unwrap().trainable);
    let mut store = EntityStore::new();
    let mut building = make_entity_owned(10, "CAGAS", 5, 5, 800, "Soviet");
    building.set_category_for_test(EntityCategory::Structure);
    // Preserve the former supplied Cargo prepend order as occupant input.
    let mut building_role = crate::sim::passenger_state::PassengerRole::default();
    building_role
        .occupants_mut()
        .set_ids_for_test(vec![3, 1]);
    insert_live_with_passenger_role(&mut store, building, building_role);
    for id in [1, 3] {
        let mut occupant = make_infantry_entity(id, "E1", 5, 5, 125);
        occupant.set_owner_for_test(test_intern("Soviet"));
        insert_live_with_passenger_role(
            &mut store,
            occupant,
            crate::sim::passenger::PassengerRole::inside_for_test(10, false),
        );
    }
    let mut victim = make_infantry_entity(2, "E2", 8, 5, 1);
    victim.set_owner_for_test(test_intern("Americans"));
    insert_live(&mut store, victim);
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 10, 2);
    // The occupant at fire index 0 shoots; the one after it is next in line.
    let (shooter, next) = {
        let occupants = store.passenger_role(10).occupants();
        assert_eq!(occupants.fire_index(), 0);
        (occupants.ids()[0], occupants.ids()[1])
    };
    tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(1));

    assert_eq!(store.health(2).map_or(0, Health::current), 0);
    let raw = |id: u64| store.get(id).unwrap().veterancy.raw().bits();
    assert_eq!(raw(10), 0, "the building never ranks");
    assert_eq!(raw(shooter), 0, "the shooter is not the one paid");
    assert_ne!(raw(next), 0, "the occupant next in line is");
}

/// A garrison's rearm is the NEXT occupant's: FireAt advances the firing
/// occupant (`0x006FF031..0x006FF085`) before `GetROF` (`0x006FF289`), which
/// takes the building's weapon through `BuildingClass::GetWeapon @
/// 0x004526F0` at the new index. A quick shooter followed by a slow one
/// therefore reloads slowly.
#[test]
fn gsi_08_05_a_mixed_garrison_rearms_with_the_next_occupants_weapon() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[InfantryTypes]\n0=E1\n1=E2\n2=E3\n\n\
[VehicleTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=CAGAS\n\n\
[CAGAS]\nStrength=800\nArmor=wood\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=5\n\n\
[E1]\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=FastGun\nOccupyWeapon=FastGun\n\n\
[E2]\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=SlowGun\nOccupyWeapon=SlowGun\n\n\
[E3]\nStrength=400\nArmor=flak\nSpeed=4\n\n\
[FastGun]\nDamage=5\nROF=10\nRange=5\nWarhead=SA\n\n\
[SlowGun]\nDamage=5\nROF=120\nRange=5\nWarhead=SA\n\n\
[SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("mixed garrison fixture parses");
    let mut store = EntityStore::new();
    let mut building = make_entity_owned(10, "CAGAS", 5, 5, 800, "Soviet");
    building.set_category_for_test(EntityCategory::Structure);
    let mut building_role = crate::sim::passenger_state::PassengerRole::default();
    building_role
        .occupants_mut()
        .set_ids_for_test(vec![3, 1]);
    insert_live_with_passenger_role(&mut store, building, building_role);
    // Whichever occupant sits at index 0 shoots with the quick gun; the one
    // after it carries the slow gun.
    let (shooter, next) = {
        let occupants = store.passenger_role(10).occupants();
        (occupants.ids()[0], occupants.ids()[1])
    };
    for (id, kind) in [(shooter, "E1"), (next, "E2")] {
        let mut occupant = make_infantry_entity(id, kind, 5, 5, 125);
        occupant.set_owner_for_test(test_intern("Soviet"));
        insert_live_with_passenger_role(
            &mut store,
            occupant,
            crate::sim::passenger::PassengerRole::inside_for_test(10, false),
        );
    }
    let mut victim = make_infantry_entity(2, "E3", 8, 5, 400);
    victim.set_owner_for_test(test_intern("Americans"));
    insert_live(&mut store, victim);
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 10, 2);
    tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(1));

    assert!(
        store.health(2).unwrap().current() < 400,
        "the quick gun fired"
    );
    assert_eq!(
        store.passenger_role(10).occupants().fire_index(),
        1,
        "the turn passed to the next occupant"
    );
    // SlowGun's 120 over two occupants is about 60 frames; FastGun's 10 would
    // be about 5.
    let rearm = store.rearm_timer(10).unwrap().duration();
    assert!(rearm > 40, "rearm {rearm} follows the slow gun");
}

/// A base defence never ranks: a BuildingType is untrainable unless its
/// section says `Trainable=yes` (constructor `0x0045E42E`), so its kills pay
/// nobody (`Record_The_Kill`, `0x00702EF5..0x00702FF5`).
#[test]
fn gsi_08_12_a_base_defence_kill_pays_nobody() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=PILL\n[VehicleTypes]\n0=HTNK\n\
         [PILL]\nStrength=400\nArmor=concrete\nCost=500\nPrimary=105mm\n\
         [HTNK]\nStrength=1\nArmor=heavy\nSpeed=4\nCost=900\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [General]\nVeteranRatio=3.0\nVeteranCap=2\n",
    ))
    .expect("defence fixture parses");
    assert!(!rules.object("PILL").unwrap().trainable);
    let mut store = EntityStore::new();
    insert_live(&mut store, make_structure_entity(1, "PILL", 5, 5, 400, 400));
    let _ = test_intern("HTNK");
    insert_live(
        &mut store,
        make_entity_owned(2, "HTNK", 8, 5, 1, "Americans"),
    );
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    align_attackers_to_targets(&mut store);
    tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(1));
    assert_eq!(store.health(2).map_or(0, Health::current), 0);
    assert_eq!(store.get(1).unwrap().veterancy.raw().bits(), 0);
}

/// `TechnoClass::FireAt 0x006FF28F..0x006FF2BE`: the duration stored from
/// every GetROF value the oracle ran (`tools/spatial_oracle/rearm_timer.py`,
/// `fire` rows, int32 extremes included) is `fireat_rearm_frames` of it,
/// halved toward zero for a berserk firer. (The rows also record the start
/// frame and the `+0x2F8` copy, which VERA does not keep.)
#[test]
fn gsi_08_05_rearm_frames_match_the_original() {
    let vectors: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/rearm_timer.json",
    ))
    .unwrap();
    let rows = vectors["fire"].as_array().unwrap();
    assert_eq!(rows.len(), 89);
    for row in rows {
        let field = |name: &str| row["input"][name].as_i64().unwrap() as i32;
        assert_eq!(
            i64::from(super::world_fire::fireat_rearm_frames(
                field("rof"),
                field("berserk") != 0
            )),
            row["duration"].as_i64().unwrap(),
            "{row}"
        );
    }
}

/// Ares TechnoClass_Fire_BerserkROFMultiplier (Ares.dll 1004A3D0, hook
/// 0x6FF28F): a berserk firer's rearm is its GetROF value times the type's
/// `Berserk.ROFMultiplier`, else `[CombatDamage] BerserkROFMultiplier`,
/// truncated toward zero.
#[test]
fn ares_berserk_rearm_takes_the_type_or_rules_multiplier() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nBerserkROFMultiplier=0.75\n[VehicleTypes]\n0=OWN\n1=RULES\n\
         [OWN]\nBerserk.ROFMultiplier=0.25\n[RULES]\nStrength=1\n",
    ))
    .unwrap();
    let global = rules.ares_techno_combat().berserk_rof_multiplier();
    let rearm = |name: &str, rof: i32| {
        let multiplier = rules
            .object(name)
            .unwrap()
            .techno_combat()
            .combat()
            .berserk_rof_multiplier(global);
        super::world_fire::ares_berserk_rearm_frames(rof, Some(multiplier))
    };
    assert_eq!(
        (rearm("OWN", 101), rearm("RULES", 101), rearm("RULES", -101)),
        (25, 75, -75)
    );
    assert_eq!(super::world_fire::ares_berserk_rearm_frames(101, None), 101);
}

/// NPATCH #2982 (NPExt changelog item 66): a garrison kill pays the shooter,
/// the rotation slot one step back from FireAt's post-advance index, instead
/// of the next occupant in line. The fixture is the stock GSI 08-12 scene.
fn npatch_a_garrison_kill_pays_the_shooter_not_the_next_in_line_with(npatch: bool, fix: bool) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[InfantryTypes]\n0=E1\n1=E2\n\n\
[VehicleTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=CAGAS\n\n\
[General]\nVeteranRatio=3.0\nVeteranCap=2\n\n\
[CAGAS]\nStrength=800\nArmor=wood\nCost=500\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=5\n\n\
[E1]\nStrength=125\nArmor=flak\nSpeed=4\nCost=200\nPrimary=M60\nOccupyWeapon=M60\n\n\
[E2]\nStrength=1\nArmor=flak\nSpeed=4\nCost=300\n\n\
[M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\n\
[SA]\nVerses=100%,100%,100%,90%,70%,25%,100%,25%,25%,0%,0%\n",
    ))
    .expect("garrison kill fixture parses");
    rules.set_npatch_fixes_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let mut store = EntityStore::new();
    let mut building = make_entity_owned(10, "CAGAS", 5, 5, 800, "Soviet");
    building.set_category_for_test(EntityCategory::Structure);
    let mut building_role = crate::sim::passenger_state::PassengerRole::default();
    building_role
        .occupants_mut()
        .set_ids_for_test(vec![3, 1]);
    insert_live_with_passenger_role(&mut store, building, building_role);
    for id in [1, 3] {
        let mut occupant = make_infantry_entity(id, "E1", 5, 5, 125);
        occupant.set_owner_for_test(test_intern("Soviet"));
        insert_live_with_passenger_role(
            &mut store,
            occupant,
            crate::sim::passenger::PassengerRole::inside_for_test(10, false),
        );
    }
    let mut victim = make_infantry_entity(2, "E2", 8, 5, 1);
    victim.set_owner_for_test(test_intern("Americans"));
    insert_live(&mut store, victim);
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 10, 2);
    let (shooter, next) = {
        let occupants = store.passenger_role(10).occupants();
        assert_eq!(occupants.fire_index(), 0);
        (occupants.ids()[0], occupants.ids()[1])
    };
    tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(1));

    assert_eq!(store.health(2).map_or(0, Health::current), 0);
    let raw = |id: u64| store.get(id).unwrap().veterancy.raw().bits();
    assert_eq!(raw(10), 0, "the building never ranks");
    assert_ne!(raw(shooter), 0, "the shooter is paid");
    assert_eq!(raw(next), 0, "the next occupant is not");
}

#[test]
fn npatch_a_garrison_kill_pays_the_shooter_not_the_next_in_line() {
    npatch_a_garrison_kill_pays_the_shooter_not_the_next_in_line_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_a_garrison_kill_pays_the_shooter_not_the_next_in_line() {
    npatch_a_garrison_kill_pays_the_shooter_not_the_next_in_line_with(false, true);
}

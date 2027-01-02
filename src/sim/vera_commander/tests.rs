use super::*;
use crate::rules::ini_parser::IniFile;

/// The commander think, attached as `vera20k_core::sim_drivers()` would.
fn attach(sim: &mut Simulation) {
    sim.attach_drivers(crate::sim::drivers::SimDrivers {
        commander: Some(driver()),
        ext: None,
        teams: None,
    });
}

#[test]
fn a_commander_sees_remote_enemies_but_still_needs_detectors() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::cloak_disguise::CloakRuntime;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=E1\n1=SPY\n\
         [E1]\nStrength=125\nSight=8\n[SPY]\nStrength=100\n[VehicleTypes]\n0=TANK\n1=HIDDEN\n\
         [TANK]\nStrength=300\n[HIDDEN]\nStrength=200\nInvisible=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 123);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    let owner = sim.interner().get("Russians").unwrap();
    let infantry = sim.interner().get("E1").unwrap();
    sim.spawn_object("E1", "Russians", 8, 8, 0, &rules).unwrap();
    let mut enemy = |kind, x, y| {
        sim.spawn_object(kind, "Americans", x, y, 0, &rules)
            .unwrap()
    };
    let visible = enemy("TANK", 9, 8);
    let cloaked = enemy("TANK", 8, 11);
    let spy = enemy("SPY", 10, 8);
    enemy("HIDDEN", 11, 8);
    let distant = enemy("TANK", 24, 24);
    let mut cloak = CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    sim.entities_mut_for_test()
        .install_cloak_record(cloaked, cloak);
    sim.entity_mut_for_test(spy)
        .unwrap()
        .disguise_mut_for_test()
        .acquire(0, Some(infantry), Some(owner));
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let seen = |sim: &Simulation| {
        let view = view::View::read(sim, &rules, &profiles, owner, true, false).unwrap();
        view.seen
            .into_iter()
            .map(|object| object.id)
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(seen(&sim), [visible, distant].into());
    sim.fog_mut_for_test().sensors_add_at(owner, (8, 11), 2);
    sim.fog_mut_for_test()
        .disguise_detect_add_at(owner, (10, 8), 2);
    assert_eq!(seen(&sim), [visible, cloaked, spy, distant].into());
}

#[test]
fn every_member_of_a_remote_formation_has_a_position_and_counts_at_full_strength() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nCost=700\nSight=1\nSpeed=6\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 50, 96);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    let owner = sim.interner().get("Russians").unwrap();
    let enemy = sim.interner().get("Americans").unwrap();
    sim.spawn_object("TANK", "Russians", 8, 8, 0, &rules)
        .unwrap();
    let mut ids = Vec::new();
    let mut friendly = Vec::new();
    for x in 49..65 {
        // The owners share the same type and sector. Their slots alternate.
        friendly.push(
            sim.spawn_object("TANK", "Russians", x, 54, 0, &rules)
                .unwrap(),
        );
        ids.push((
            sim.spawn_object("TANK", "Americans", x, 55, 0, &rules)
                .unwrap(),
            x,
        ));
    }
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let ordinary = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert_eq!(ordinary.seen.len(), ids.len());
    let mut world = view::FrameWorldIndex::default();
    world.rebuild(&sim, &rules, &profiles, true);
    let view =
        view::View::read_with_index(&sim, &rules, &profiles, owner, false, false, &world).unwrap();
    for &(id, x) in &ids {
        assert_eq!(view.contact(id).unwrap().cell, (x, 55));
    }
    let found = |sites: &[_]| {
        view.intruders(&profiles, sites.iter().copied())
            .into_iter()
            .map(|e| e.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        found(&[((50, 55), 1), ((51, 55), 1), ((67, 55), 3)]),
        [ids[0].0, ids[1].0, ids[2].0, ids[3].0, ids[15].0]
    );
    assert!(found(&[((0, 0), 25)]).is_empty());
    assert!(found(&[]).is_empty());
    assert_eq!(
        found(&[((51, 55), 30), ((52, 55), 27)]),
        view.contacts().map(|unit| unit.id).collect::<Vec<_>>(),
        "overlapping defenses preserve encounter order and never count a unit twice"
    );
    let mut memory = view::Memory::default();
    view.remember(&mut memory);
    assert_eq!(memory.objects.len(), 1);
    let (army, _) = view.known_enemy(&memory, &profiles);
    assert_eq!((army.hp, army.value), (16 * 300, 16 * 700));
    let plan = production::planning_enemy(&view, &memory, &profiles, &BrainTuning::default(), &sim);
    assert_eq!((plan.vehicles, plan.units.hp), (16, army.hp));
    let other =
        view::View::read_with_index(&sim, &rules, &profiles, enemy, false, false, &world).unwrap();
    assert!(other.contact(ids[1].0).is_none());
    for id in friendly {
        assert!(view.contact(id).is_none());
        assert!(other.contact(id).is_some());
    }
    drop(other);
    sim.despawn_entity_for_test(ids[0].0);
    sim.despawn_entity_for_test(ids[1].0);
    world.rebuild(&sim, &rules, &profiles, true);
    let updated =
        view::View::read_with_index(&sim, &rules, &profiles, owner, false, false, &world).unwrap();
    updated.remember(&mut memory);
    assert!(updated.contact(ids[1].0).is_none());
    assert_eq!(view.contact(ids[1].0).unwrap().cell, (50, 55));
    assert_eq!(updated.known_enemy(&memory, &profiles).0.hp, 14 * 300);
}

#[test]
fn the_first_rally_faces_a_nearby_rival_before_any_yard_stands() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
        [MCV]\nStrength=300\nSpeed=6\nDeploysInto=YARD\n[YARD]\nConstructionYard=yes\nStrength=600\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 53, 96);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    sim.spawn_object("MCV", "Russians", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("MCV", "Americans", 80, 68, 0, &rules)
        .unwrap();
    sim.spawn_object("MCV", "Americans", 46, 22, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.base_center = (12, 12);
    view.starts = vec![(12, 12), (83, 71), (15, 39)];
    assert_eq!(view.rival_start(), Some((46, 22)));
    view.seen.clear();
    assert_eq!(view.rival_start(), Some((15, 39)));
    view.starts.truncate(1);
    assert_eq!(view.rival_start(), None);
}

#[test]
fn gaps_do_not_limit_the_commander() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSight=3\n\
         [BuildingTypes]\n0=GAP\n[GAP]\nStrength=300\nGapGenerator=yes\nGapRadiusInCells=4\nPowered=no\n",
    )).unwrap();
    let mut sim = rival_arena(&rules, 123);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_spy_sat_active_for_test(true);
    sim.spawn_object("E1", "Russians", 4, 4, 0, &rules).unwrap();
    sim.spawn_object("GAP", "Americans", 20, 20, 0, &rules)
        .unwrap();
    let covered = sim
        .spawn_object("E1", "Americans", 21, 20, 0, &rules)
        .unwrap();
    let exposed = sim
        .spawn_object("E1", "Americans", 29, 16, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert!(view.seen.iter().any(|object| object.id == exposed));
    assert!(view.seen.iter().any(|object| object.id == covered));
}

#[test]
fn commander_survey_never_reveals_remote_cells_to_human_allies_or_original_ai() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::{HouseDifficulty, HouseState};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n2=French\n3=Germans\n\
        [VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSight=3\nSpeed=6\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 123, 80);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let player = sim.interner().get("Americans").unwrap();
    let vera = sim.interner().get("Russians").unwrap();
    let adaptive = sim.interner_mut_for_test().intern("French");
    let original = sim.interner_mut_for_test().intern("Germans");
    for id in [adaptive, original] {
        sim.register_house(HouseState::new(id, 1, None, false, 0, 10));
    }
    for (id, profile) in [
        (vera, AiProfile::Vera),
        (adaptive, AiProfile::Adaptive),
        (original, AiProfile::Original),
    ] {
        let house = sim.houses_mut_for_test().get_mut(&id).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(profile, &rules, 0, 0);
    }
    sim.house_alliances_mut_for_test().insert(
        "AMERICANS".into(),
        ["RUSSIANS".into(), "FRENCH".into()].into(),
    );
    for name in ["RUSSIANS", "FRENCH"] {
        sim.house_alliances_mut_for_test()
            .insert(name.into(), ["AMERICANS".into()].into());
    }
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    for (i, name) in ["Americans", "Russians", "French"].iter().enumerate() {
        sim.spawn_object("TANK", name, 5 + i as u16, 5, 0, &rules)
            .unwrap();
    }
    let enemy = sim
        .spawn_object("TANK", "Germans", 60, 60, 0, &rules)
        .unwrap();
    for (frame, fog) in [(30, false), (300, true)] {
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(80, 80);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = fog;
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        let before = sim.fog().by_owner().len();
        run_vera_commanders(&mut sim, &rules, &mut FrameEffects::default());
        for id in [vera, adaptive] {
            let commander = sim.houses()[&id].vera_commander().unwrap();
            assert_eq!(commander.memory.objects[&enemy].seen, frame);
            assert_eq!(commander.memory.objects[&enemy].cell, (60, 60));
            assert!(commander.army.scout.is_none());
        }
        assert_eq!(sim.fog().by_owner().len(), before);
        for id in [player, original] {
            assert!(sim.houses()[&id].vera_commander().is_none());
            assert!(!sim.fog().is_cell_visible(id, 60, 60));
            assert!(!sim.fog().is_cell_revealed(id, 60, 60));
        }
    }
}

#[test]
fn a_match_snapshot_restores_the_commanders_last_enemy_sighting() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::snapshot::GameSnapshot;

    crate::test_fixture::on_game_stack(|| {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSight=8\n",
        )).unwrap();
        let mut sim = rival_arena(&rules, 7);
        attach(&mut sim);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        sim.spawn_object("E1", "Russians", 8, 8, 0, &rules).unwrap();
        let enemy = sim
            .spawn_object("E1", "Americans", 9, 8, 0, &rules)
            .unwrap();
        sim.advance_tick(&[], Some(&rules), None, None, 33);
        let state = sim.houses().get(&owner).unwrap().vera_commander().unwrap();
        assert_eq!(state.memory.objects[&enemy].cell, (9, 8));
        assert!(state.next_think > sim.session().binary_frame());
        let bytes = GameSnapshot::save_validated(&sim, 1, 2, "scouting", 0);
        let restored = GameSnapshot::load(&bytes)
            .unwrap()
            .restore_references_for_test()
            .unwrap();
        assert_eq!(
            restored.houses().get(&owner).unwrap().vera_commander(),
            Some(state)
        );
    });
}

#[test]
fn dice_roll_alike_from_one_draw() {
    let rolls = |roll| {
        let mut dice = Dice::new(roll);
        (0..8).map(|_| dice.next()).collect::<Vec<u32>>()
    };
    assert_eq!(rolls(7), rolls(7));
    assert_ne!(rolls(7), rolls(8));
    // One think's numbers differ from each other.
    let seven = rolls(7);
    assert!(seven.windows(2).all(|pair| pair[0] != pair[1]));
}

#[test]
fn a_slave_miner_counts_as_a_refinery() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=NAREFN\n1=YAREFN\n2=NAPOWR\n[VehicleTypes]\n0=SMIN\n\
         [AI]\nBuildRefinery=NAREFN,YAREFN\n\
         [NAREFN]\nRefinery=yes\n[YAREFN]\nResourceGatherer=yes\nResourceDestination=yes\nUndeploysInto=SMIN\n\
         [NAPOWR]\n[SMIN]\nDeploysInto=YAREFN\n",
    ))
    .unwrap();
    let is = |name: &str| model::is_refinery(&rules, rules.object(name).unwrap());
    assert!(is("NAREFN"));
    assert!(
        is("YAREFN"),
        "a BuildRefinery= building without Refinery=yes"
    );
    assert!(!is("NAPOWR"));
}

/// A conscript, a heavy tank and a flak track, as the retail rules have them.
const FIGHT_RULES: &str = "\
    [InfantryTypes]
    0=E2
    [VehicleTypes]
    0=HTNK
    1=HTK
    [Warheads]
    0=AP
    1=SA
    2=FlakTWH
    [E2]
    Strength=125
    Armor=flak
    Cost=100
    Primary=M1Carbine
    [HTNK]
    Strength=400
    Armor=heavy
    Cost=900
    Primary=120mm
    [HTK]
    Strength=180
    Armor=heavy
    Cost=500
    Primary=FlakTrackGun
    [M1Carbine]
    Damage=15
    ROF=25
    Range=4
    Projectile=InvisibleLow
    Warhead=SA
    [120mm]
    Damage=90
    ROF=65
    Range=5.75
    Projectile=Cannon
    Warhead=AP
    [FlakTrackGun]
    Damage=25
    ROF=25
    Range=5
    Projectile=FlakTProj
    Warhead=FlakTWH
    [InvisibleLow]
    [Cannon]
    [FlakTProj]
    [AP]
    CellSpread=.3
    PercentAtMax=.5
    Verses=25%,25%,15%,75%,100%,100%,65%,45%,60%,60%,100%
    [SA]
    Verses=100%,80%,80%,50%,25%,25%,75%,50%,25%,100%,100%
    [FlakTWH]
    CellSpread=1.0
    PercentAtMax=1.0
    Verses=150%,125%,100%,60%,10%,10%,30%,20%,10%,100%,100%
    ";

#[test]
fn merging_a_scaled_force_keeps_the_rounded_totals() {
    let rules = RuleSet::from_ini(&IniFile::from_str(FIGHT_RULES)).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    let units = [interner.intern("HTNK"), interner.intern("HTK")];
    let profiles = model::Profiles::new(&interner, &rules);
    let mut force = model::Force::default();
    for id in units {
        force.add(id, profiles.get(id).unwrap(), 3);
    }
    let half = force.scaled(50);
    let mut merged = model::Force::default();
    merged.merge(&half);
    assert_eq!((merged.hp, merged.value), (3, force.value / 2));
    assert!(merged.parts().eq(half.parts()));
}

#[test]
fn a_force_is_held_up_by_the_part_it_hardly_hurts() {
    let rules = RuleSet::from_ini(&IniFile::from_str(FIGHT_RULES)).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in ["E2", "HTNK", "HTK"] {
        interner.intern(name);
    }
    let profiles = model::Profiles::new(&interner, &rules);
    let force = |parts: &[(&str, i32)]| {
        let mut force = model::Force::default();
        for &(name, count) in parts {
            let id = interner.get(name).unwrap();
            let profile = profiles.get(id).unwrap();
            for _ in 0..count {
                force.add(id, profile, profile.hp);
            }
        }
        force
    };
    let ratio = |a: &model::Force, b: &model::Force| model::ratio(a, b, &profiles);
    // Two forces of 4500 credits.
    let flak = force(&[("HTK", 9)]);
    let tanks = force(&[("HTNK", 5)]);
    let infantry = force(&[("E2", 8)]);
    let mixed = force(&[("E2", 8), ("HTNK", 4)]);
    // Against infantry alone the flak tracks do better than the tanks...
    assert!(ratio(&flak, &infantry) > ratio(&tanks, &infantry));
    // ...but where tanks fight beside the infantry, the flak tracks cannot
    // break the tanks and lose.
    assert!(ratio(&tanks, &mixed) > ratio(&flak, &mixed));
    assert!(ratio(&flak, &mixed) < 50);
    // Beside the tanks, flak tracks take the infantry: the two together
    // destroy the mix sooner than the tanks alone.
    let both = force(&[("HTNK", 5), ("HTK", 4)]);
    let per_tank = |army: &model::Force| army.rate_vs(&mixed, &profiles);
    assert!(per_tank(&both) > per_tank(&tanks) * 3 / 2);
    // One type against one part deals its own rate.
    let tank = profiles.get(interner.get("HTNK").unwrap()).unwrap();
    let track = profiles.get(interner.get("HTK").unwrap()).unwrap();
    assert_eq!(
        force(&[("HTNK", 1)]).rate_vs(&force(&[("HTK", 1)]), &profiles),
        tank.rate_vs(track)
    );
    // Nothing to fight, no rate.
    assert_eq!(
        force(&[("HTNK", 3)]).rate_vs(&model::Force::default(), &profiles),
        0
    );
}

/// A dog, a Terror Drone and a heavy tank as the retail rules have them: the
/// dog and the drone carry the scanner they never fire.
const SCANNER_RULES: &str = "\
[InfantryTypes]
0=ADOG
[VehicleTypes]
0=DRON
1=HTNK
[Warheads]
0=ParasiteDog
1=Parasite
2=SA
3=AP
[ADOG]
Strength=100
Armor=none
Cost=200
Primary=GoodTeeth
Secondary=VirtualScanner
[DRON]
Strength=100
Armor=special_1
Cost=500
Primary=DroneJump
Secondary=VirtualScanner
[HTNK]
Strength=400
Armor=heavy
Cost=900
Primary=120mm
[GoodTeeth]
Damage=30
ROF=30
Range=1.5
Projectile=ADOGJUMP
Warhead=ParasiteDog
[DroneJump]
Damage=50
ROF=60
Range=1.83
Projectile=JUMP
Warhead=Parasite
[VirtualScanner]
Damage=1
Range=5
NeverUse=yes
Projectile=InvisibleAll
Warhead=SA
[120mm]
Damage=90
ROF=65
Range=5.75
Projectile=Cannon
Warhead=AP
[ADOGJUMP]
AA=no
[JUMP]
AA=no
[InvisibleAll]
AA=yes
AG=yes
[Cannon]
[ParasiteDog]
Verses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%
Parasite=yes
[Parasite]
Verses=100%,100%,100%,100%,100%,100%,0%,0%,0%,0%,0%
Parasite=yes
[SA]
Verses=100%,80%,80%,50%,25%,25%,75%,50%,25%,100%,100%
[AP]
Verses=25%,25%,15%,75%,100%,100%,65%,45%,60%,60%,100%
";

#[test]
fn a_scanner_it_never_fires_hurts_nothing() {
    let rules = RuleSet::from_ini(&IniFile::from_str(SCANNER_RULES)).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in ["ADOG", "DRON", "HTNK"] {
        interner.intern(name);
    }
    let profiles = model::Profiles::new(&interner, &rules);
    let get = |name: &str| profiles.get(interner.get(name).unwrap()).unwrap();
    let (dog, drone, tank) = (get("ADOG"), get("DRON"), get("HTNK"));
    // The dog bites infantry and nothing else; it hunts no vehicle.
    assert!(dog.rate_vs(dog) > 0);
    assert_eq!(dog.rate_vs(tank), 0);
    assert_eq!(dog.rate_vs_buildings(), 0);
    assert!(!dog.hits_air());
    assert!(!dog.parasite);
    // The drone latches onto vehicles.
    assert!(drone.rate_vs(tank) > 0);
    assert!(drone.parasite);
    // Each reaches as far as its bite, not the scanner's 5 cells.
    assert_eq!((dog.range, drone.range), (1, 1));
}

/// A Dreadnought and a V3 that strike with their missiles, a dolphin that
/// hits only ships, and a tank (retail values).
const SPAWNER_RULES: &str = "\
[General]
V3RocketType=V3ROCKET
V3RocketDamage=200
DMislType=DMISL
DMislDamage=300
[CombatDamage]
V3Warhead=V3WH
DMislWarhead=DMISLWH
[VehicleTypes]
0=DRED
1=V3
2=HTNK
3=DLPH
4=DEST
[AircraftTypes]
0=V3ROCKET
1=DMISL
2=ASW
[Warheads]
0=V3WH
1=DMISLWH
2=Special
3=AP
4=Sonic
5=APSplash
[DRED]
Strength=800
Armor=heavy
Cost=2000
Naval=yes
Primary=DredLauncher
Spawns=DMISL
SpawnsNumber=2
SpawnRegenRate=80
SpawnReloadRate=0
[V3]
Strength=150
Armor=light
Cost=800
Primary=V3Launcher
Spawns=V3ROCKET
SpawnsNumber=1
SpawnRegenRate=400
SpawnReloadRate=0
[V3ROCKET]
Strength=50
Spawned=yes
MissileSpawn=yes
Ammo=1
Cost=50
[DMISL]
Strength=50
Spawned=yes
MissileSpawn=yes
Ammo=1
Cost=50
[HTNK]
Strength=400
Armor=heavy
Cost=900
Primary=120mm
[DLPH]
Strength=200
Armor=light
Cost=500
Naval=yes
Underwater=yes
LandTargeting=1
NavalTargeting=5
Primary=SonicZap
[DEST]
Strength=600
Armor=heavy
Cost=1000
Naval=yes
NavalTargeting=1
Primary=155mm
Secondary=ASWLauncher
Spawns=ASW
SpawnsNumber=1
SpawnRegenRate=500
SpawnReloadRate=200
[ASW]
Strength=30
Spawned=yes
Ammo=1
NavalTargeting=2
LandTargeting=1
Primary=ASWBomb
[155mm]
Damage=60
ROF=110
Range=8
Projectile=Cannon
Warhead=AP
[ASWLauncher]
Damage=1
ROF=150
Range=-2
Spawner=yes
Projectile=InvisibleHigh
Warhead=Special
[ASWBomb]
Damage=50
Range=3
Projectile=Cannon
Warhead=APSplash
[APSplash]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[DredLauncher]
Damage=50
ROF=50
Burst=2
Range=25
Spawner=yes
Projectile=InvisibleHigh
Warhead=Special
[V3Launcher]
Damage=1
ROF=150
Range=18
Spawner=yes
Projectile=InvisibleHigh
Warhead=Special
[120mm]
Damage=90
ROF=65
Range=5.75
Projectile=Cannon
Warhead=AP
[SonicZap]
Damage=60
ROF=60
Range=5
Projectile=Invisible
Warhead=Sonic
[InvisibleHigh]
[Invisible]
[Cannon]
[Special]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[V3WH]
CellSpread=1
PercentAtMax=.25
Verses=100%,90%,80%,90%,70%,70%,100%,100%,50%,80%,0%
[DMISLWH]
CellSpread=1.5
PercentAtMax=.25
Verses=100%,90%,80%,100%,80%,80%,85%,65%,28%,80%,0%
[AP]
Verses=25%,25%,15%,75%,100%,100%,65%,45%,60%,60%,100%
[Sonic]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

fn spawner_profiles() -> (crate::sim::intern::StringInterner, model::Profiles) {
    let rules = RuleSet::from_ini(&IniFile::from_str(SPAWNER_RULES)).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in [
        "DRED", "V3", "HTNK", "DLPH", "DEST", "V3ROCKET", "DMISL", "ASW",
    ] {
        interner.intern(name);
    }
    let profiles = model::Profiles::new(&interner, &rules);
    (interner, profiles)
}

#[test]
fn a_spawner_strikes_with_its_missiles() {
    let (interner, profiles) = spawner_profiles();
    let get = |name: &str| profiles.get(interner.get(name).unwrap()).unwrap();
    let (dread, v3, tank) = (get("DRED"), get("V3"), get("HTNK"));
    // Two 300-damage missiles each 80 frames' regrowth and a flight, not the
    // launcher's own damage of 50: well past what a tank's gun deals.
    assert!(
        dread.rate_vs(tank) > tank.rate_vs(tank) * 2,
        "{} vs {}",
        dread.rate_vs(tank),
        tank.rate_vs(tank)
    );
    assert!(dread.rate_vs_buildings() > 0);
    assert_eq!(dread.range, 25);
    // One 200-damage rocket every 400 frames and its flight: about 350.
    let v3_rate = v3.rate_vs(tank);
    assert!((200..600).contains(&v3_rate), "{v3_rate}");
    assert_eq!(v3.range, 18);
    // The missiles themselves are no units of the army.
    assert_eq!(get("V3ROCKET").kind, model::Kind::Other);
    // A Destroyer's anti-submarine Ospreys, which strike only under the
    // water, add nothing on land, nor their launcher's endless reach: it
    // reaches as far as its gun.
    let destroyer = get("DEST");
    assert_eq!(destroyer.range, 8);
    assert_eq!(destroyer.rate_vs(tank), 60 * 1000 / 110 * 100 / 100);
}

#[test]
fn a_unit_that_neither_hurts_nor_is_hurt_takes_no_part() {
    let (interner, profiles) = spawner_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let get = |name: &str| profiles.get(id(name)).unwrap();
    let (tank, dolphin) = (get("HTNK"), get("DLPH"));
    // Neither reaches the other: the dolphin hits no land, the tank no
    // submerged dolphin.
    assert_eq!((tank.rate_vs(dolphin), dolphin.rate_vs(tank)), (0, 0));
    let mut tanks = model::Force::default();
    tanks.add(id("HTNK"), tank, tank.hp);
    let mut with_dolphins = tanks.clone();
    for _ in 0..10 {
        with_dolphins.add(id("DLPH"), dolphin, dolphin.hp);
    }
    // Ten dolphins add nothing to a tank's fight with a tank.
    assert_eq!(
        model::ratio(&with_dolphins, &tanks, &profiles),
        model::ratio(&tanks, &tanks, &profiles)
    );
    assert_eq!(model::ratio(&tanks, &with_dolphins, &profiles), 100);
    assert!(with_dolphins.engaged(&tanks, &profiles).value < with_dolphins.value);
}

/// An IFV and a Battle Fortress with the infantry that fires from them, a
/// dog, and the enemy's conscript and heavy tank, as the retail rules have
/// them.
const CARRIER_RULES: &str = "\
[InfantryTypes]
0=E1
1=GGI
2=ADOG
3=E2
4=ENGINEER
[VehicleTypes]
0=FV
1=BFRT
2=HTNK
[Warheads]
0=SSA
1=SA
2=GUARDWH
3=HE
4=HARVWH
5=AP
6=Mechanical
7=ParasiteDog
[CombatDamage]
OpenToppedDamageMultiplier=1.2
OpenToppedRangeBonus=2
[E1]
Strength=125
Armor=none
Cost=200
Speed=4
Primary=M60
Secondary=Para
Deployer=yes
DeployFire=yes
OpenTransportWeapon=1
IFVMode=2
[GGI]
Strength=100
Armor=none
Cost=400
Speed=3
Primary=M60
Secondary=MissileLauncher
Deployer=yes
DeployFire=yes
OpenTransportWeapon=1
IFVMode=16
[ADOG]
Strength=100
Armor=none
Cost=200
Speed=8
Primary=GoodTeeth
IFVMode=0
[E2]
Strength=125
Armor=flak
Cost=100
Speed=4
Primary=M1Carbine
[ENGINEER]
Strength=75
Armor=none
Cost=500
Speed=4
Engineer=yes
IFVMode=1
[FV]
Strength=200
Armor=light
Cost=600
Speed=10
Passengers=1
SizeLimit=1
Gunner=yes
TurretCount=4
WeaponCount=17
Weapon1=HoverMissile
Weapon2=RepairBullet
Weapon3=CRM60
Weapon17=CRMissileLauncher
[BFRT]
Strength=600
Armor=heavy
Cost=2000
Speed=4
Passengers=5
SizeLimit=2
OpenTopped=yes
Crusher=yes
OmniCrusher=yes
Primary=20mmRapid
[HTNK]
Strength=400
Armor=heavy
Cost=900
Speed=6
Crusher=yes
Primary=120mm
[M60]
Damage=15
ROF=20
Range=4
Projectile=InvisibleLow
Warhead=SA
[Para]
Damage=25
ROF=15
Range=5
Projectile=InvisibleLow
Warhead=SSA
[MissileLauncher]
Damage=40
ROF=40
Range=8
Projectile=AAHeatSeeker2
Warhead=GUARDWH
[GoodTeeth]
Damage=30
ROF=30
Range=1.5
Projectile=InvisibleLow
Warhead=ParasiteDog
[M1Carbine]
Damage=15
ROF=25
Range=4
Projectile=InvisibleLow
Warhead=SA
[HoverMissile]
Damage=25
ROF=50
Range=6
Burst=2
Projectile=AAHeatSeeker2
Warhead=HE
[RepairBullet]
Damage=-50
ROF=80
Range=1.8
Projectile=InvisibleLow
Warhead=Mechanical
[CRM60]
Damage=25
ROF=15
Range=6
Projectile=InvisibleLow
Warhead=SSA
[CRMissileLauncher]
Damage=30
ROF=40
Range=8
Burst=2
Projectile=AAHeatSeeker2
Warhead=GUARDWH
[20mmRapid]
Damage=30
ROF=20
Range=5.5
Projectile=InvisibleLow
Warhead=HARVWH
[120mm]
Damage=90
ROF=65
Range=5.75
Projectile=Cannon
Warhead=AP
[InvisibleLow]
[Cannon]
[AAHeatSeeker2]
AA=yes
AG=yes
[SSA]
Verses=100%,100%,100%,60%,40%,40%,75%,50%,25%,100%,100%
[SA]
Verses=100%,80%,80%,50%,25%,25%,75%,50%,25%,100%,100%
[GUARDWH]
CellSpread=.5
PercentAtMax=.5
Verses=20%,20%,20%,100%,50%,100%,10%,10%,10%,100%,100%
[HE]
CellSpread=.5
PercentAtMax=.5
Verses=100%,100%,100%,70%,70%,35%,75%,40%,20%,80%,100%
[HARVWH]
Verses=100%,80%,70%,50%,20%,20%,20%,15%,10%,400%,100%
[AP]
CellSpread=.3
PercentAtMax=.5
Verses=25%,25%,15%,75%,100%,100%,65%,45%,60%,60%,100%
[Mechanical]
Verses=0%,0%,0%,100%,100%,100%,0%,0%,0%,100%,100%
[ParasiteDog]
Verses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%
";

fn carrier_profiles() -> (crate::sim::intern::StringInterner, model::Profiles) {
    let rules = RuleSet::from_ini(&IniFile::from_str(CARRIER_RULES)).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in ["E1", "GGI", "ADOG", "E2", "ENGINEER", "FV", "BFRT", "HTNK"] {
        interner.intern(name);
    }
    let profiles = model::Profiles::new(&interner, &rules);
    (interner, profiles)
}

#[test]
fn a_gunner_sets_its_ifv_weapon() {
    use model::Part;
    let (interner, profiles) = carrier_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let empty = profiles.get(id("FV")).unwrap();
    assert!(empty.gunner && !empty.open_topped);
    let tank = profiles.get(id("HTNK")).unwrap();
    let conscript = profiles.get(id("E2")).unwrap();
    let with = |gunner: &str| profiles.part(Part::Gunner(id("FV"), id(gunner))).unwrap();
    // An empty IFV fires its two hover missiles: 25 x 2 per 50 frames, HE
    // at 35% on heavy armor, splashing a little.
    assert_eq!(
        empty.rate_vs(tank),
        25 * 2 * 1000 / 50 * 35 / 100 * 122 / 100
    );
    // A Guardian GI turns it into a tank hunter that also hits aircraft...
    let guardian = with("GGI");
    assert!(guardian.rate_vs(tank) > empty.rate_vs(tank) * 3 / 2);
    assert!(guardian.hits_air());
    assert_eq!(guardian.range, 8);
    // ...a GI into an infantry killer, about as good as its hover missiles
    // splashing infantry.
    let gi = with("E1");
    assert!(gi.rate_vs(conscript) * 10 > empty.rate_vs(conscript) * 9);
    assert!(gi.rate_vs(conscript) > guardian.rate_vs(conscript) * 3);
    assert!(gi.rate_vs(tank) * 2 < guardian.rate_vs(tank));
    // A dog leaves it as it was, so it is no gunner; the gunner's cost is
    // the carrier's too.
    assert!(profiles.part(Part::Gunner(id("FV"), id("ADOG"))).is_none());
    assert_eq!(gi.cost, 600 + 200);
    assert_eq!(gi.hp, empty.hp + 125);
    assert_eq!(gi.armor, empty.armor);
    assert_eq!(gi.kind, model::Kind::Vehicle);
}

#[test]
fn riders_fire_out_of_a_battle_fortress_behind_its_armor() {
    use model::Part;
    let (interner, profiles) = carrier_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let fortress = profiles.get(id("BFRT")).unwrap();
    assert!(fortress.open_topped && !fortress.gunner);
    let tank = profiles.get(id("HTNK")).unwrap();
    // A GI fires its Para out of it (`OpenTransportWeapon=1`) 1.2 times as
    // hard and two cells farther, behind its heavy armor; a dog bites
    // nothing from there.
    let rider = Part::Rider(id("BFRT"), id("E1"));
    let gi = profiles.part(rider).unwrap();
    assert_eq!(gi.rate_vs(tank), 25 * 1000 / 15 * 40 / 100 * 120 / 100);
    assert_eq!(gi.range, 5 + 2);
    assert_eq!(gi.armor, fortress.armor);
    assert!(!gi.crushable && !gi.deploys);
    assert!(profiles.part(Part::Rider(id("BFRT"), id("ADOG"))).is_none());
    // Five GIs aboard add their fire, their cost and their health, as long
    // as the carrier's lasts.
    let mut loaded = model::Force::default();
    let five = vec![id("E1"); 5];
    loaded.add_loaded(&profiles, id("BFRT"), fortress.hp, &five);
    assert_eq!(loaded.hp, 600 + 5 * 125);
    assert_eq!(loaded.value, 2000 + 5 * 200);
    let mut worn = model::Force::default();
    worn.add_loaded(&profiles, id("BFRT"), fortress.hp / 2, &five);
    assert_eq!(worn.hp, 300 + 5 * 62);
    let mut walking = model::Force::default();
    walking.add_loaded(&profiles, id("BFRT"), fortress.hp, &[]);
    let e1 = profiles.get(id("E1")).unwrap();
    for _ in 0..5 {
        walking.add(id("E1"), e1, e1.hp);
    }
    // Against conscripts, whose rifles hardly scratch its armor, they do far
    // better aboard than on foot beside it.
    let mut conscripts = model::Force::default();
    let e2 = profiles.get(id("E2")).unwrap();
    for _ in 0..15 {
        conscripts.add(id("E2"), e2, e2.hp);
    }
    let edge = |army: &model::Force| model::edge(army, &conscripts, &profiles);
    assert!(
        edge(&loaded) > edge(&walking) * 3 / 2,
        "{} {}",
        edge(&loaded),
        edge(&walking)
    );
    // Riders come out again.
    let mut out = loaded.clone();
    for _ in 0..5 {
        out.remove(rider, gi, gi.hp);
    }
    assert_eq!((out.hp, out.value), (600, 2000));
    assert!(
        out.parts()
            .all(|(part, _, _)| part == Part::Plain(id("BFRT")))
    );
}

#[test]
fn the_best_gunner_answers_the_enemy() {
    use model::Part;
    let (interner, profiles) = carrier_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let enemy = |name: &str, count: usize| {
        let mut force = model::Force::default();
        let profile = profiles.get(id(name)).unwrap();
        for _ in 0..count {
            force.add(id(name), profile, profile.hp);
        }
        force
    };
    let ifv = |gunner: &str| {
        let mut force = model::Force::default();
        let fv = profiles.get(id("FV")).unwrap();
        force.add_loaded(&profiles, id("FV"), fv.hp, &[id(gunner)]);
        force
    };
    let tanks = enemy("HTNK", 2);
    let infantry = enemy("E2", 8);
    let edge = |army: &model::Force, enemy: &model::Force| model::edge(army, enemy, &profiles);
    assert!(edge(&ifv("GGI"), &tanks) > edge(&ifv("E1"), &tanks));
    assert!(edge(&ifv("E1"), &infantry) > edge(&ifv("GGI"), &infantry));
    // The loaded IFV is one part, as its gunner made it.
    assert!(
        ifv("GGI")
            .parts()
            .all(|(part, _, _)| part == Part::Gunner(id("FV"), id("GGI")))
    );
}

#[test]
fn an_engineer_makes_an_ifv_mend_vehicles() {
    use model::Part;
    let (interner, profiles) = carrier_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    // An empty IFV fires its first weapon only: it mends nothing.
    let empty = profiles.get(id("FV")).unwrap();
    assert!(!empty.repairs());
    // With an engineer it fires RepairBullet: 50 health per 80 frames on
    // vehicles, nothing on infantry, and it hurts nothing.
    let (carrier, gunner, kit) = profiles.repair_kit().unwrap();
    assert_eq!((carrier, gunner), (id("FV"), id("ENGINEER")));
    let tank = profiles.get(id("HTNK")).unwrap();
    let gi = profiles.get(id("E1")).unwrap();
    assert_eq!(kit.repair[tank.armor], 50 * 1000 / 80);
    assert_eq!(kit.repair[gi.armor], 0);
    assert_eq!(kit.repair_range, 1);
    assert!(!kit.hits_ground() && !kit.hits_air());
    assert_eq!(kit.kind, model::Kind::Vehicle);
    assert!(std::ptr::eq(
        kit,
        profiles
            .part(Part::Gunner(id("FV"), id("ENGINEER")))
            .unwrap()
    ));
}

/// A heavy tank, a flak track that fires only at aircraft, a Kirov and a
/// Nighthawk, after the retail rules.
const AIR_RULES: &str = "\
[VehicleTypes]
0=HTNK
1=HTK
[AircraftTypes]
0=ZEP
1=SHAD
[Warheads]
0=AP
1=FlakWH
2=BlimpHE
[HTNK]
Strength=400
Armor=heavy
Cost=900
Speed=6
Primary=120mm
[HTK]
Strength=180
Armor=heavy
Cost=500
Speed=8
Primary=FlakTrackAAGun
[ZEP]
Strength=2000
Armor=heavy
Cost=2000
Speed=2
Primary=BlimpBomb
[SHAD]
Strength=200
Armor=light
Cost=1000
Speed=14
Primary=BlackHawkCannon
Passengers=5
SizeLimit=2
PreventAttackMove=yes
CanPassiveAquire=no
[120mm]
Damage=90
ROF=65
Range=5.75
Projectile=Cannon
Warhead=AP
[FlakTrackAAGun]
Damage=50
ROF=20
Range=8
Projectile=FlakProj
Warhead=FlakWH
[BlimpBomb]
Damage=150
ROF=60
Range=1.5
Projectile=BombProj
Warhead=BlimpHE
[BlackHawkCannon]
Damage=40
ROF=40
Range=6
Projectile=Cannon
Warhead=AP
[Cannon]
[FlakProj]
AA=yes
AG=no
[BombProj]
[AP]
Verses=25%,25%,15%,75%,100%,100%,65%,45%,60%,60%,100%
[FlakWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[BlimpHE]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

fn air_profiles() -> (crate::sim::intern::StringInterner, model::Profiles) {
    let rules = RuleSet::from_ini(&IniFile::from_str(AIR_RULES)).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in ["HTNK", "HTK", "ZEP", "SHAD"] {
        interner.intern(name);
    }
    let profiles = model::Profiles::new(&interner, &rules);
    (interner, profiles)
}

#[test]
fn seen_fliers_draw_anti_air() {
    let (interner, profiles) = air_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let force = |parts: &[(&str, i32)]| {
        let mut force = model::Force::default();
        for &(name, count) in parts {
            let profile = profiles.get(id(name)).unwrap();
            for _ in 0..count {
                force.add(id(name), profile, profile.hp);
            }
        }
        force
    };
    let army = force(&[("HTNK", 8)]);
    let ground = force(&[("HTNK", 6)]);
    let air = force(&[("ZEP", 4)]);
    let mut whole = ground.clone();
    whole.merge(&air);
    let worth = |situation: &production::Situation, name: &str| {
        let profile = profiles.get(id(name)).unwrap();
        let mut with = army.clone();
        with.add(id(name), profile, profile.hp);
        let base = production::edges(&army, situation, &profiles);
        production::worth(
            &with,
            situation,
            base,
            profile.speed,
            profile.cost,
            &profiles,
        )
    };
    let fronts = |balance: bool| production::Situation {
        enemy: whole.clone(),
        enemy_units: ground.clone(),
        enemy_air: air.clone(),
        balance,
        ..Default::default()
    };
    // Kirovs a front of their own, the first flak track lifts that front
    // from nothing...
    assert!(worth(&fronts(false), "HTK") > 0);
    // ...and weighed by the root of the edges, a ratio of forces, it is
    // worth more than one more tank against tanks the army already beats.
    assert!(worth(&fronts(true), "HTK") > worth(&fronts(true), "HTNK"));
    // Against tanks alone, a tank is worth more than a flak track.
    let tanks = production::Situation {
        enemy: ground.clone(),
        enemy_units: ground.clone(),
        balance: true,
        ..Default::default()
    };
    assert!(worth(&tanks, "HTNK") > worth(&tanks, "HTK"));
}

#[test]
fn a_nighthawk_is_a_flying_transport() {
    let (interner, profiles) = air_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let nighthawk = profiles.get(id("SHAD")).unwrap();
    // It fires only where it is told: the army leads it as a carrier.
    assert_eq!(nighthawk.kind, model::Kind::Transport);
    assert!(nighthawk.flies);
    assert!(profiles.lifts().any(|(type_id, _)| type_id == id("SHAD")));
    // Only anti-aircraft fire hits it.
    let tank = profiles.get(id("HTNK")).unwrap();
    let flak = profiles.get(id("HTK")).unwrap();
    assert_eq!(tank.rate_vs(nighthawk), 0);
    assert!(flak.rate_vs(nighthawk) > 0);
}

#[test]
fn attacks_teach_it_how_far_to_trust_its_odds() {
    let record = army::AttackRecord {
        odds: 200,
        value: 10000,
        defense: 5000,
        ..Default::default()
    };
    // An even trade leaves the trust be: it bled the enemy as much as
    // itself.
    assert_eq!(army::trust_after(80, &record, 5000, 5000), 80);
    // A quarter of what it lost broke: half the trust, at most half.
    assert_eq!(army::trust_after(80, &record, 8000, 2000), 40);
    assert_eq!(army::trust_after(80, &record, 8000, 0), 40);
    // Half of what it lost: by the root, about seven tenths.
    assert_eq!(army::trust_after(100, &record, 6000, 3000), 70);
    // A good trade wins a quarter back, to 100 at most.
    assert_eq!(army::trust_after(40, &record, 2000, 8000), 50);
    assert_eq!(army::trust_after(90, &record, 0, 3000), 100);
    // A skirmish that lost little and broke nothing tells nothing.
    assert_eq!(army::trust_after(60, &record, 1000, 0), 60);
}

/// A heavy tank whose shells break walls, as the retail AP warhead does,
/// and a flak track whose shells do not.
const BRIDGE_RULES: &str = "\
[VehicleTypes]
0=HTNK
1=HTK
[Warheads]
0=AP
1=FlakGroundWH
[HTNK]
Strength=400
Armor=heavy
Cost=900
Speed=6
Primary=120mm
[HTK]
Strength=180
Armor=heavy
Cost=500
Speed=8
Primary=FlakTrackGun
[120mm]
Damage=90
ROF=65
Range=5.75
Projectile=Cannon
Warhead=AP
[FlakTrackGun]
Damage=50
ROF=20
Range=8
Projectile=Cannon
Warhead=FlakGroundWH
[Cannon]
[AP]
Wall=yes
Verses=25%,25%,15%,75%,100%,100%,65%,45%,60%,60%,100%
[FlakGroundWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

#[test]
fn wall_breaking_shells_can_drop_a_bridge() {
    let rules = RuleSet::from_ini(&IniFile::from_str(BRIDGE_RULES)).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in ["HTNK", "HTK"] {
        interner.intern(name);
    }
    let profiles = model::Profiles::new(&interner, &rules);
    let blow = |name: &str| {
        profiles
            .get(interner.get(name).unwrap())
            .unwrap()
            .bridge_blow
    };
    // Each 120mm shell breaks a bridge of strength 1500 about once in 17.
    assert_eq!(blow("HTNK"), 90);
    assert_eq!(blow("HTK"), 0);
}

/// Attack-move passed these farmhouses in a retail skirmish. Occupier infantry
/// may claim the one by its base while a distant unoccupied building stays intact.
#[test]
fn a_brutal_conscript_garrisons_the_nearby_farm_and_spares_the_empty_one() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for abilities_claimed in [false, true] {
        check_civilian_garrison_orders(&battle.rules, abilities_claimed);
    }
}

fn check_civilian_garrison_orders(rules: &RuleSet, abilities_claimed: bool) {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::combat::TargetKind;
    use crate::sim::house_state::{HouseDifficulty, HouseState};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::{FrameEffects, TickLane};

    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 379, 56);
    let ai = sim.intern("Russians");
    let player = sim.intern("Americans");
    let neutral = sim.intern("Neutral");
    let mut civilians = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    crate::sim::commander_bridge::fixtures::resolve_multiplay_passive(
        &mut civilians,
        rules,
        Some("Neutral"),
    );
    sim.register_house(civilians);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(56, 56);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let house = sim.houses_mut_for_test().get_mut(&ai).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Vera, rules, 0, 0);
    crate::sim::commander_bridge::fixtures::set_base_center(house, (12, 16));
    sim.spawn_object("NAPOWR", "Russians", 12, 16, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 48, 48, 0, rules)
        .unwrap();
    let nearby = sim
        .spawn_object("CAFRMA", "Neutral", 16, 16, 0, rules)
        .unwrap();
    let remote = sim
        .spawn_object("CAFARM01", "Neutral", 40, 35, 0, rules)
        .unwrap();
    for x in 7..16 {
        sim.spawn_object("E2", "Russians", x, 12, 0, rules).unwrap();
    }
    let patrol = sim
        .spawn_object("E2", "Russians", 38, 35, 0, rules)
        .unwrap();
    assert!(sim.apply_command(
        "Russians",
        &crate::sim::command::Command::AttackMove {
            entity_id: patrol,
            target: None,
            destination: Some(TargetKind::Cell(44, 35)),
        },
        Some(rules)
    ));
    // A mapped army bunker can accept infantry but keeps its passive owner.
    let passive_bunker = sim
        .spawn_object("NABNKR", "Neutral", 11, 8, 0, rules)
        .expect("neutral bunker on clear ground");
    if abilities_claimed {
        assert_eq!(
            sim.claim_for_test(
                "Russians",
                vera20k_wasm_ext_abi::DOMAIN_ABILITIES as u8,
                rules
            ),
            vera20k_wasm_ext_abi::Status::Ok
        );
    }
    attach(&mut sim);
    let initial_health = sim.entities().health(remote).unwrap().current();
    let mut manned = false;
    for _ in 0..600 {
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
            !frame.fire_events.iter().any(
                |shot| matches!(shot.target, TargetKind::Entity(id) if id == nearby || id == remote)
            ),
            "the Conscripts opened fire on a civilian farmhouse"
        );
        assert!(
            sim.entities()
                .get(passive_bunker)
                .unwrap()
                .passenger_role()
                .occupants()
                .is_empty(),
            "the commander cannot claim an authored army bunker from the civilian house"
        );
        if sim
            .entities()
            .get(nearby)
            .unwrap()
            .passenger_role()
            .occupants()
            .ids()
            .iter()
            .any(|&id| {
                sim.entities()
                    .get(id)
                    .is_some_and(|soldier| soldier.owner() == ai)
            })
        {
            manned = true;
        }
    }
    assert_eq!(
        manned, !abilities_claimed,
        "only the controller that owns garrison orders assigns a defender"
    );
    let (untouched, untouched_core) = sim.entities().get_with_core(remote).unwrap();
    assert_eq!(untouched_core.health().current(), initial_health);
    assert!(untouched.passenger_role().occupants().is_empty());
}

/// Red Alert 2's civilian buildings: no `CanOccupyFire=`, the garrison gun on
/// the building's own slots (`[CAFRMA] Primary=AlliedOccupyW`,
/// `Secondary=SovietOccupyW`). `CABNK` is a Yuri's Revenge-style garrison
/// that names `CanOccupyFire=`. Red Alert 2's garrison gun skips
/// `OccupyDamageMultiplier=` but, as the sim does, keeps
/// `OccupyROFMultiplier=`.
const RA2_GARRISON_RULES: &str = "\
[Countries]
0=Americans
1=Russians
2=Neutral
[Sides]
GDI=Americans
Nod=Russians
Civilian=Neutral
[Neutral]
MultiplayPassive=true
Side=Civilian
[CombatDamage]
OccupyDamageMultiplier=1.5
OccupyROFMultiplier=2.0
OccupyWeaponRange=5
[BuildingTypes]
0=NAPOWR
1=GAPOWR
2=CAFRMA
3=CABNK
[InfantryTypes]
0=E1
1=E2
[NAPOWR]
Strength=750
Cost=600
Owner=Russians
TechLevel=1
Power=100
[GAPOWR]
Strength=750
Cost=600
Owner=Americans
TechLevel=1
Power=100
[CAFRMA]
Strength=400
TechLevel=-1
CanBeOccupied=yes
MaxNumberOccupants=10
Primary=AlliedOccupyW
Secondary=SovietOccupyW
[CABNK]
Strength=400
TechLevel=-1
CanBeOccupied=yes
CanOccupyFire=yes
MaxNumberOccupants=5
[E1]
Strength=125
Cost=200
Speed=4
Sight=5
Owner=Americans
TechLevel=1
Occupier=yes
Primary=M60
OccupyWeapon=UCM60
[E2]
Strength=125
Cost=100
Speed=4
Sight=5
Owner=Russians
TechLevel=1
Occupier=yes
Primary=M1Carbine
[AlliedOccupyW]
Damage=30
ROF=15
Range=7
Warhead=SA
Projectile=BULLET
[SovietOccupyW]
Damage=20
ROF=20
Range=7
Warhead=SA
Projectile=BULLET
[M60]
Damage=15
ROF=20
Range=4
Warhead=SA
Projectile=BULLET
[UCM60]
Damage=20
ROF=10
Range=4
Warhead=SA
Projectile=BULLET
[M1Carbine]
Damage=10
ROF=20
Range=4
Warhead=SA
Projectile=BULLET
[BULLET]
AG=yes
[Warheads]
0=SA
[SA]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

/// In RA2 Mode a garrison's occupants fire the building's own Primary,
/// plain, once each, as far as it reaches; a Yuri's Revenge garrison keeps
/// its occupants' `OccupyWeapon=` under the multipliers. Without RA2 Mode a
/// building lacking `CanOccupyFire=` holds no shooters.
#[test]
fn ra2_garrison_riders_fire_the_buildings_own_gun() {
    use model::Part;
    for ra2 in [false, true] {
        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            RA2_GARRISON_RULES,
        ))
        .unwrap();
        rules.set_ra2_for_test(ra2);
        let mut interner = crate::sim::intern::StringInterner::new();
        for name in ["E1", "E2", "CAFRMA", "CABNK", "NAPOWR"] {
            interner.intern(name);
        }
        let profiles = model::Profiles::new(&interner, &rules);
        let id = |name: &str| interner.get(name).unwrap();
        let target = profiles.get(id("NAPOWR")).unwrap();
        let farm = profiles.get(id("CAFRMA")).unwrap();
        let bunker = profiles.get(id("CABNK")).unwrap();
        assert_eq!(farm.occupy_fire, ra2, "ra2={ra2}");
        assert_eq!(bunker.occupy_fire, !ra2, "ra2={ra2}");
        // An empty occupiable building never fires its garrison gun on its own.
        assert_eq!(farm.rate_vs(target), 0, "ra2={ra2}");
        assert_eq!(farm.range, 0, "ra2={ra2}");
        let gi = profiles.part(Part::Rider(id("CAFRMA"), id("E1")));
        let conscript = profiles.part(Part::Rider(id("CAFRMA"), id("E2")));
        let mut empty = model::Force::default();
        empty.add_loaded(&profiles, id("CAFRMA"), farm.hp, &[]);
        let mut held = model::Force::default();
        held.add_loaded(&profiles, id("CAFRMA"), farm.hp, &[id("E2"); 5]);
        let total_rate = |force: &model::Force| -> i64 {
            force
                .parts()
                .map(|(part, count, _)| profiles.part(part).unwrap().rate_vs(target) * count / 100)
                .sum()
        };
        assert_eq!(total_rate(&empty), 0, "ra2={ra2}");
        if ra2 {
            // AlliedOccupyW: 30 every 15 frames, whoever pulls the trigger,
            // without the damage multiplier but twice as often, 7 cells out.
            for rider in [gi.unwrap(), conscript.unwrap()] {
                assert_eq!(rider.rate_vs(target), 30 * 1000 / 15 * 2);
                assert_eq!(rider.range, 7);
                assert_eq!(rider.armor, farm.armor);
                assert_eq!(rider.kind, model::Kind::Infantry);
            }
            // A held farm counts its five guns and no extra empty-shell gun.
            assert_eq!(held.hp, i64::from(farm.hp) + 5 * 125);
            assert_eq!(total_rate(&held), 5 * (30 * 1000 / 15 * 2));
            assert!(
                held.parts()
                    .any(|(part, _, _)| part == Part::Rider(id("CAFRMA"), id("E2")))
            );
        } else {
            assert!(gi.is_none() && conscript.is_none());
            assert_eq!(held.hp, i64::from(farm.hp));
            assert_eq!(total_rate(&held), 0);
        }
        // A Yuri's Revenge garrison: the GI's UCM60, 20 every 10 frames,
        // 1.5 times as hard and twice as often, five cells past half a 1x1
        // foundation.
        let bunker_gi = profiles.part(Part::Rider(id("CABNK"), id("E1")));
        if ra2 {
            // In RA2 Mode it too fires its own Primary, which it lacks.
            assert!(bunker_gi.is_none());
        } else {
            let bunker_gi = bunker_gi.unwrap();
            assert_eq!(bunker_gi.rate_vs(target), 20 * 1000 / 10 * 150 / 100 * 2);
            assert_eq!(bunker_gi.range, 5);
        }
    }
}

/// In RA2 Mode, whose civilian buildings name no `CanOccupyFire=`, a VERA
/// Conscript still claims the empty farmhouse by its base; the same building
/// without RA2 Mode is no garrison and stays empty. Synthetic rules: no
/// retail data needed.
#[test]
fn a_vera_conscript_garrisons_an_ra2_farmhouse() {
    assert!(
        ra2_farmhouse_claimed(true),
        "RA2 Mode: the Conscript moves in"
    );
    assert!(
        !ra2_farmhouse_claimed(false),
        "no CanOccupyFire without RA2 Mode: nothing to fire from"
    );
}

fn ra2_farmhouse_claimed(ra2: bool) -> bool {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::{HouseDifficulty, HouseState};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::{FrameEffects, TickLane};

    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        RA2_GARRISON_RULES,
    ))
    .unwrap();
    rules.set_ra2_for_test(ra2);
    let rules = &rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 379, 56);
    let ai = sim.intern("Russians");
    let player = sim.intern("Americans");
    let neutral = sim.intern("Neutral");
    let mut civilians = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    crate::sim::commander_bridge::fixtures::resolve_multiplay_passive(
        &mut civilians,
        rules,
        Some("Neutral"),
    );
    sim.register_house(civilians);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(56, 56);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let house = sim.houses_mut_for_test().get_mut(&ai).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Vera, rules, 0, 0);
    crate::sim::commander_bridge::fixtures::set_base_center(house, (12, 16));
    sim.spawn_object("NAPOWR", "Russians", 12, 16, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 48, 48, 0, rules)
        .unwrap();
    let farm = sim
        .spawn_object("CAFRMA", "Neutral", 16, 16, 0, rules)
        .unwrap();
    for x in 7..16 {
        sim.spawn_object("E2", "Russians", x, 12, 0, rules).unwrap();
    }
    attach(&mut sim);
    for _ in 0..600 {
        sim.advance_app_frame(
            &[],
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
        if sim
            .entities()
            .get(farm)
            .unwrap()
            .passenger_role()
            .occupants()
            .ids()
            .iter()
            .any(|&id| {
                sim.entities()
                    .get(id)
                    .is_some_and(|soldier| soldier.owner() == ai)
            })
        {
            return true;
        }
    }
    false
}

/// Yuri's Revenge-style garrisons: civilian farmhouses (`TechLevel=-1`, they
/// change hands with their occupants) and a Soviet Battle Bunker.
const CLAIM_RULES: &str = "\
[Countries]
0=Americans
1=Russians
2=Neutral
[Sides]
GDI=Americans
Nod=Russians
Civilian=Neutral
[Neutral]
MultiplayPassive=true
Side=Civilian
[CombatDamage]
OccupyDamageMultiplier=1.2
OccupyROFMultiplier=1.2
OccupyWeaponRange=5
[BuildingTypes]
0=NAPOWR
1=GAPOWR
2=CAFRMA
3=NABNKR
[InfantryTypes]
0=E2
[NAPOWR]
Strength=750
Cost=600
Owner=Russians
TechLevel=1
Power=100
[GAPOWR]
Strength=750
Cost=600
Owner=Americans
TechLevel=1
Power=100
[CAFRMA]
Strength=400
TechLevel=-1
CanBeOccupied=yes
CanOccupyFire=yes
MaxNumberOccupants=10
[NABNKR]
Strength=600
Cost=500
Owner=Russians
TechLevel=1
CanBeOccupied=yes
CanOccupyFire=yes
MaxNumberOccupants=5
[E2]
Strength=125
Cost=100
Speed=4
Sight=9
Owner=Russians
TechLevel=1
Occupier=yes
Primary=M1Carbine
OccupyWeapon=UCM1Carbine
[M1Carbine]
Damage=10
ROF=20
Range=4
Warhead=SA
Projectile=BULLET
[UCM1Carbine]
Damage=20
ROF=20
Range=4
Warhead=SA
Projectile=BULLET
[BULLET]
AG=yes
[Warheads]
0=SA
[SA]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

/// The VERA AI seat (`ClaimEachGarrison=yes`) claims both farmhouses by its
/// base with one Conscript each, adds one more to each, and mans the Battle
/// Bunker it gets later with the share of its infantry that is left; the
/// stable profile crams that share into the farmhouse it took first and
/// leaves the bunker empty. Synthetic rules: no retail data needed.
#[test]
fn vera_ai_claims_each_farmhouse_and_fills_its_battle_bunker() {
    use crate::rules::vera_ai::AiProfile;
    let (farms, bunker) = garrisons_manned(AiProfile::Adaptive);
    assert!(
        farms.iter().all(|&inside| (1..=2).contains(&inside)),
        "VERA AI: each farmhouse holds one or two, got {farms:?}"
    );
    assert!(bunker >= 2, "VERA AI: the bunker is manned, got {bunker}");
    let (farms, bunker) = garrisons_manned(AiProfile::Vera);
    assert!(
        farms.iter().any(|&inside| inside > 2),
        "stable profile: a farmhouse is crammed, got {farms:?}"
    );
    assert_eq!(bunker, 0, "stable profile: the bunker stays empty");
}

/// The occupants of each farmhouse and of the Battle Bunker after a VERA
/// house of `profile` with 21 Conscripts at home has played 900 frames, the
/// bunker standing from frame 600 (before its army sets out).
fn garrisons_manned(profile: crate::rules::vera_ai::AiProfile) -> (Vec<usize>, usize) {
    use crate::sim::house_state::{HouseDifficulty, HouseState};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::{FrameEffects, TickLane};

    let rules =
        RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(CLAIM_RULES)).unwrap();
    let rules = &rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 379, 56);
    let ai = sim.intern("Russians");
    let player = sim.intern("Americans");
    let neutral = sim.intern("Neutral");
    let mut civilians = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    crate::sim::commander_bridge::fixtures::resolve_multiplay_passive(
        &mut civilians,
        rules,
        Some("Neutral"),
    );
    sim.register_house(civilians);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(56, 56);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let house = sim.houses_mut_for_test().get_mut(&ai).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(profile, rules, 0, 0);
    crate::sim::commander_bridge::fixtures::set_base_center(house, (12, 16));
    sim.spawn_object("NAPOWR", "Russians", 12, 16, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 48, 48, 0, rules)
        .unwrap();
    let farms = [
        sim.spawn_object("CAFRMA", "Neutral", 17, 16, 0, rules)
            .unwrap(),
        sim.spawn_object("CAFRMA", "Neutral", 12, 21, 0, rules)
            .unwrap(),
    ];
    for x in 5..12 {
        for y in [10, 11, 12] {
            sim.spawn_object("E2", "Russians", x, y, 0, rules).unwrap();
        }
    }
    attach(&mut sim);
    let mut bunker = None;
    for frame in 0..900 {
        if frame == 600 {
            bunker = Some(
                sim.spawn_object("NABNKR", "Russians", 7, 17, 0, rules)
                    .unwrap(),
            );
        }
        sim.advance_app_frame(
            &[],
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    }
    let inside = |id: u64| {
        sim.entities()
            .get(id)
            .unwrap()
            .passenger_role()
            .occupants()
            .ids()
            .iter()
            .filter(|&&soldier| {
                sim.entities()
                    .get(soldier)
                    .is_some_and(|soldier| soldier.owner() == ai)
            })
            .count()
    };
    (
        farms.iter().map(|&farm| inside(farm)).collect(),
        inside(bunker.unwrap()),
    )
}

#[test]
fn smart_macro_wants_ore_purifier_without_starving_opening_infantry() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[AI]\nBuildRadar=GAAIRC\nBuildTech=GATECH\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=GACNST\n1=GAPILE\n2=GAAIRC\n3=GATECH\n4=GAOREP\n5=NACLON\n\
         [InfantryTypes]\n0=E1\n1=ENGINEER\n\
         [Warheads]\n0=SA\n\
         [GACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [GAPILE]\nStrength=500\nCost=500\nOwner=Americans,Russians\nFactory=InfantryType\nTechLevel=1\n\
         [GAAIRC]\nStrength=600\nCost=1000\nOwner=Americans,Russians\nTechLevel=1\n\
         [GATECH]\nStrength=600\nCost=2000\nOwner=Americans,Russians\nTechLevel=1\n\
         [NACLON]\nStrength=700\nCost=2500\nOwner=Russians\nPrerequisite=GATECH\nCloning=yes\nTechLevel=1\n\
         [GAOREP]\nStrength=800\nCost=2500\nOwner=Americans,Russians\nPrerequisite=GATECH\nOrePurifier=yes\nTechLevel=1\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nSight=6\nOwner=Americans,Russians\nTechLevel=1\nPrimary=M60\n\
         [ENGINEER]\nStrength=75\nCost=500\nSpeed=4\nSight=6\nOwner=Americans,Russians\nTechLevel=1\nEngineer=yes\n\
         [M60]\nDamage=15\nROF=20\nRange=4\nWarhead=SA\nProjectile=BULLET\n\
         [BULLET]\nAG=yes\n[SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 17);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(10_000);
    }
    sim.spawn_object("GACNST", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GAPILE", "Russians", 10, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GAAIRC", "Russians", 14, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GATECH", "Russians", 18, 6, 0, &rules)
        .unwrap();
    for i in 0..8 {
        sim.spawn_object("E1", "Russians", 6 + i, 12, 0, &rules)
            .unwrap();
    }
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();

    // After Radar + Battle Lab stand, SmartMacro wants GAOREP (OrePurifier).
    let gaorep_idx = rules.object("GAOREP").unwrap().base_plan_type_index;
    assert_eq!(
        wanted_building(&sim, &rules, &view, false, true, true, false, false, 0),
        Some(gaorep_idx),
        "SmartMacro=yes should select GAOREP (OrePurifier) once Battle Lab stands"
    );
    assert_eq!(
        wanted_building(&sim, &rules, &view, false, true, false, false, false, 0),
        None,
        "SmartMacro=no keeps legacy wanted_building without OrePurifier"
    );

    // Once the purifier stands, a buildable cloning facility also earns
    // its place. The same type flag serves Soviet and Yuri rules.
    sim.spawn_object("GAOREP", "Russians", 18, 10, 0, &rules).unwrap();
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert_eq!(
        wanted_building(&sim, &rules, &view, false, true, true, false, false, 0),
        Some(rules.object("NACLON").unwrap().base_plan_type_index)
    );
    sim.spawn_object("NACLON", "Russians", 18, 14, 0, &rules).unwrap();
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert_eq!(
        wanted_building(&sim, &rules, &view, false, true, true, false, false, 0),
        None
    );

    // With 0 war factories and 8 infantry standing, Barracks still trains defenders
    // (plan.reserve already protects the next non-defense building's credits).
    let factories = production::Factories::of(&view, &profiles, &rules, &sim);
    let tuning = BrainTuning::default();
    let mut situation = production::Situation {
        land_reach: true,
        wants_engineer: false,
        ..production::Situation::default()
    };
    let (plan_def, _) = production::plan(
        &sim, &rules, &view, &profiles, &factories, &situation, &tuning,
    );
    let e1_idx = rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Infantry, "E1")
        .unwrap();
    assert_eq!(
        plan_def.infantry,
        vec![e1_idx],
        "SmartMacro keeps training opening infantry to hold early rushes"
    );
    situation.wants_engineer = true;
    let (plan_eng, _) = production::plan(
        &sim, &rules, &view, &profiles, &factories, &situation, &tuning,
    );
    let eng_idx = rules
        .type_array_index(
            crate::rules::object_type::ObjectCategory::Infantry,
            "ENGINEER",
        )
        .unwrap();
    assert_eq!(
        plan_eng.infantry.first().copied(),
        Some(eng_idx),
        "SmartMacro still prioritizes engineer for tech capture"
    );

    // The opening budget ends ordinary recruitment before a factory is
    // ready. Specialist slots stay available, and a real rush reopens it.
    for i in 0..6 {
        sim.spawn_object("E1", "Russians", 6 + i, 14, 0, &rules)
            .unwrap();
    }
    let next = BrainTuning {
        next_gen: true,
        ..tuning
    };
    let mut opening = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let (plan, _) = production::plan(
        &sim, &rules, &opening, &profiles, &factories, &situation, &next,
    );
    assert_eq!(plan.infantry.first(), Some(&eng_idx));
    situation.wants_engineer = false;
    let (plan, _) = production::plan(
        &sim, &rules, &opening, &profiles, &factories, &situation, &next,
    );
    assert!(plan.infantry.is_empty());
    sim.spawn_object("E1", "Americans", 11, 13, 0, &rules)
        .unwrap();
    opening = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert!(!opening.seen.is_empty());
    let (plan, _) = production::plan(
        &sim, &rules, &opening, &profiles, &factories, &situation, &next,
    );
    assert_eq!(plan.infantry.first(), Some(&e1_idx));
}

#[test]
fn smart_macro_prioritizes_first_war_factory_before_second_refinery() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[AI]\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=NACNST\n1=NAREFN\n2=NAWEAP\n\
         [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [NAREFN]\nStrength=900\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 23);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(2_500);
    }
    sim.spawn_object("NACNST", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("NAREFN", "Russians", 10, 6, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let naweap_idx = rules.object("NAWEAP").unwrap().base_plan_type_index;
    let narefn_idx = rules.object("NAREFN").unwrap().base_plan_type_index;

    let mut smart_state = CommanderState::default();
    let smart_tuning = BrainTuning {
        smart_macro: true,
        ..BrainTuning::default()
    };
    think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut smart_state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        smart_state.wanted_building,
        Some(naweap_idx),
        "SmartMacro=yes should build the 1st War Factory before a 2nd Refinery"
    );

    // Once NAWEAP is actively building, SmartMacro immediately stages the 2nd Refinery ahead of defenses.
    let naweap_id = sim.interner().get("NAWEAP").unwrap();
    sim.production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(
            owner,
            crate::sim::production::ProductionCategory::Building,
            naweap_id,
            1,
            2000,
        );
    let mut staged_state = CommanderState::default();
    think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut staged_state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        staged_state.wanted_building,
        Some(narefn_idx),
        "once War Factory #1 is building, SmartMacro should immediately stage Refinery #2"
    );

    let mut legacy_state = CommanderState::default();
    let legacy_tuning = BrainTuning {
        smart_macro: false,
        ..BrainTuning::default()
    };
    think(
        &sim,
        &rules,
        &profiles,
        &legacy_tuning,
        owner,
        &mut legacy_state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        legacy_state.wanted_building,
        Some(narefn_idx),
        "SmartMacro=no preserves legacy 2nd-refinery-first ordering"
    );
}

/// A 64-cell arena where the Russians play VERA AI at Hard with a yard at
/// (20, 32), a war factory at (24, 32) and refineries with their top-left
/// cells at `refineries`, and ore fields of 25 full cells centred on each of
/// `fields`.
fn field_arena(
    rules: &RuleSet,
    fields: &[(u16, u16)],
    refineries: &[(u16, u16)],
) -> (Simulation, InternedId) {
    field_arena_with_water(rules, fields, refineries, &[])
}

/// The same with Water on `water`.
fn field_arena_with_water(
    rules: &RuleSet,
    fields: &[(u16, u16)],
    refineries: &[(u16, u16)],
    water: &[(u16, u16)],
) -> (Simulation, InternedId) {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 3, 64);
    if !water.is_empty() {
        crate::sim::arena_fixture::flood(&mut sim, rules, 64, water.iter().copied());
    }
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        house.set_base_center_for_test(Some((20, 32)));
        crate::sim::commander_bridge::fixtures::anchor_base_plan(house, (20, 32));
    }
    sim.spawn_object("GACNST", "Russians", 20, 32, 0, rules)
        .unwrap();
    sim.spawn_object("GAWEAP", "Russians", 24, 32, 0, rules)
        .unwrap();
    for &(x, y) in refineries {
        sim.spawn_object("GAREFN", "Russians", x, y, 0, rules)
            .unwrap();
    }
    for &(fx, fy) in fields {
        crate::sim::commander_bridge::fixtures::place_ore(
            &mut sim,
            (fy - 2..=fy + 2).flat_map(|y| (fx - 2..=fx + 2).map(move |x| (x, y))),
        );
    }
    (sim, owner)
}

fn field_rules() -> RuleSet {
    field_tech_rules(1000)
}

fn field_tech_rules(radar_price: i32) -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[AI]\nBuildConst=GACNST\nBuildRefinery=GAREFN\nBuildWeapons=GAWEAP\nBuildRadar=GARADR\nBuildTech=LAB\nAIBaseSpacing=1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=GACNST\n1=GAREFN\n2=GAWEAP\n3=GARADR\n4=LAB\n\
         [GACNST]\nStrength=1000\nCost=3000\nSight=8\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nFoundation=3x3\n\
         [GAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=GACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\nFoundation=3x3\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=GACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\nFoundation=3x3\n\
         [LAB]\nStrength=1000\nCost=2000\nPrerequisite=GARADR\nOwner=Americans,Russians\nAIBuildThis=yes\nTechLevel=1\n\
         [GARADR]\nStrength=1000\nCost={radar_price}\nOwner=Americans,Russians\nPrerequisite=GACNST\nAIBuildThis=yes\nTechLevel=1\nFoundation=2x2\n{}",
        crate::sim::tiberium::test_support::tiberium_rules_text()
    )))
    .unwrap()
}

/// What a think of `owner`'s commander wants built, with
/// `RefineriesPerField=` as given.
fn wanted_with_fields(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    per_field: bool,
) -> Option<i32> {
    let profiles = model::Profiles::new(sim.interner(), rules);
    let tuning = BrainTuning {
        refinery_at_ore: true,
        refineries_per_field: per_field,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    think(
        sim,
        rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    state.wanted_building
}

#[test]
fn vera_ai_builds_a_refinery_for_an_ore_field_no_refinery_serves_ahead_of_its_radar() {
    let rules = field_rules();
    let index = |name: &str| Some(rules.object(name).unwrap().base_plan_type_index);
    let (east, south) = ((31, 31), (20, 42));
    // Later in the match, with money to spare: a base with two refineries,
    // one by the east field and one by no ore, wants its radar next.
    let arena = |refineries: &[(u16, u16)]| {
        let (mut sim, owner) = field_arena(&rules, &[east, south], refineries);
        sim.session_mut_for_test().set_binary_frame_for_test(16_000);
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .add_credits(5_000);
        (sim, owner)
    };
    let (sim, owner) = arena(&[(31, 35), (8, 24)]);
    assert_eq!(
        wanted_with_fields(&sim, &rules, owner, false),
        index("GARADR"),
        "RefineriesPerField=no: the radar goes ahead of a third refinery"
    );
    assert_eq!(
        wanted_with_fields(&sim, &rules, owner, true),
        index("GAREFN"),
        "the south field, which no refinery serves, gets its refinery first"
    );
    // Once a refinery serves the south field too, the radar.
    let (sim, owner) = arena(&[(31, 35), (8, 24), (south.0 - 1, south.1 + 3)]);
    assert_eq!(
        wanted_with_fields(&sim, &rules, owner, true),
        index("GARADR"),
        "every field in reach has its refinery"
    );
}

#[test]
fn the_field_target_only_adds_to_the_refinery_schedule() {
    assert_eq!(
        per_field_target(2, 3, || panic!("not asked below the schedule")),
        3,
        "below the schedule it wants the schedule's refinery"
    );
    assert_eq!(
        per_field_target(3, 3, || 3),
        3,
        "no open field: the schedule"
    );
    assert_eq!(
        per_field_target(3, 3, || 4),
        4,
        "an open field: one more sooner"
    );
    assert_eq!(
        per_field_target(4, 3, || 4),
        4,
        "the field target never cuts it"
    );
    assert_eq!(
        per_field_target(3, 4, || 2),
        4,
        "nor does a smaller field target"
    );
    assert_eq!(
        per_field_target(4, 4, || 3),
        4,
        "not even once it has the schedule's"
    );
    // The field target itself: the first two first, and none past the most.
    let rules = field_rules();
    let (sim, owner) = field_arena(&rules, &[(20, 42)], &[]);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert_eq!(
        field_refinery_target(&sim, &rules, &view, 0),
        REFINERIES_FIRST
    );
    assert_eq!(
        field_refinery_target(&sim, &rules, &view, 2),
        3,
        "an unserved field in reach: one more"
    );
    assert_eq!(
        field_refinery_target(&sim, &rules, &view, FIELD_REFINERIES_MOST),
        FIELD_REFINERIES_MOST,
        "no more past the most"
    );
}

/// What a think of `owner`'s commander wants built, with `RefineryAtOre=`
/// on and `RefineryNeedsOre=` as given.
fn wanted_with_ore_check(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    needs_ore: bool,
) -> Option<i32> {
    let profiles = model::Profiles::new(sim.interner(), rules);
    let tuning = BrainTuning {
        refinery_at_ore: true,
        refinery_needs_ore: needs_ore,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    think(
        sim,
        rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    state.wanted_building
}

/// At frame 12,000 the clock wants a fourth refinery. A base with two, one
/// by the east field and one by no ore, builds it only by ore no refinery
/// of it serves; ore its harvesters cannot get to (a field ringed by water)
/// does not count.
#[test]
fn vera_ai_adds_a_scheduled_refinery_only_by_ore_its_refineries_do_not_serve() {
    let rules = field_rules();
    let index = |name: &str| Some(rules.object(name).unwrap().base_plan_type_index);
    let (east, south) = ((31, 31), (20, 42));
    let refineries = [(31, 35), (8, 24)];
    let at_12000 = |(sim, owner): (Simulation, InternedId)| {
        let mut sim = sim;
        sim.session_mut_for_test().set_binary_frame_for_test(12_000);
        (sim, owner)
    };
    // Only the east field, which a refinery serves.
    let (sim, owner) = at_12000(field_arena(&rules, &[east], &refineries));
    assert_eq!(
        wanted_with_ore_check(&sim, &rules, owner, false),
        index("GAREFN"),
        "RefineryNeedsOre=no: the clock's refinery"
    );
    assert_ne!(
        wanted_with_ore_check(&sim, &rules, owner, true),
        index("GAREFN"),
        "no ore left that no refinery serves: no refinery"
    );
    // The south field, which none serves.
    let (sim, owner) = at_12000(field_arena(&rules, &[east, south], &refineries));
    assert_eq!(
        wanted_with_ore_check(&sim, &rules, owner, true),
        index("GAREFN"),
        "the south field gets the clock's refinery"
    );
    // The south field ringed by water: the harvesters get to none of it.
    let moat: Vec<(u16, u16)> = (36..49)
        .flat_map(|y| (14..27).map(move |x| (x, y)))
        .filter(|&(x, y)| x == 14 || x == 26 || y == 36 || y == 48)
        .collect();
    let (sim, owner) = at_12000(field_arena_with_water(
        &rules,
        &[east, south],
        &refineries,
        &moat,
    ));
    assert_ne!(
        wanted_with_ore_check(&sim, &rules, owner, true),
        index("GAREFN"),
        "ore across the water does not count"
    );
}

#[test]
fn a_scheduled_refinery_waits_for_ore_only_past_the_first_ones() {
    assert_eq!(
        ore_schedule(1, 3, || panic!("not asked for the first ones")),
        3,
        "its first refineries come whatever the ore"
    );
    assert_eq!(
        ore_schedule(3, 3, || panic!("not asked once it has the schedule's")),
        3,
        "nothing to add"
    );
    assert_eq!(
        ore_schedule(2, 3, || false),
        2,
        "the clock's refinery waits while no ore waits for it"
    );
    assert_eq!(
        ore_schedule(2, 3, || true),
        3,
        "and comes with ore no refinery serves"
    );
}

/// `RefineryNeedsOre=` keeps nothing of its own: after a save and a load
/// the commander reads the ore and its harvesters' zones afresh and wants
/// what it wanted before.
#[test]
fn the_refinery_ore_check_reads_the_map_afresh_after_a_load() {
    let rules = field_rules();
    let (mut sim, owner) = field_arena(&rules, &[(31, 31), (20, 42)], &[(31, 35), (8, 24)]);
    sim.session_mut_for_test().set_binary_frame_for_test(12_000);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        refinery_at_ore: true,
        refinery_needs_ore: true,
        ..BrainTuning::default()
    };
    let run = |state: &mut CommanderState| {
        think(
            &sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            state,
            Dice::new(1),
            true,
        );
        state.wanted_building
    };
    let mut state = CommanderState::default();
    let refinery = Some(rules.object("GAREFN").unwrap().base_plan_type_index);
    assert_eq!(run(&mut state), refinery);
    let json = serde_json::to_string(&state).unwrap();
    let mut loaded: CommanderState = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded, state);
    assert_eq!(run(&mut loaded), refinery, "after the load as before");
    assert_eq!(loaded, {
        run(&mut state);
        state
    });
}

#[test]
fn smart_macro_scales_yuri_slave_miners_without_double_queuing_smin() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::production::ProductionCategory;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[AI]\nBuildRefinery=YAREFN\nBuildWeapons=YAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=YACNST\n1=YAREFN\n2=YAWEAP\n\
         [VehicleTypes]\n0=SMIN\n\
         [YACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [YAREFN]\nStrength=900\nCost=1500\nOwner=Americans,Russians\nPrerequisite=YACNST\nRefinery=yes\nUndeploysInto=SMIN\nAIBuildThis=yes\nTechLevel=1\n\
         [YAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=YACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [SMIN]\nStrength=900\nCost=1500\nSpeed=4\nOwner=Americans,Russians\nDeploysInto=YAREFN\nTechLevel=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 29);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(1_000);
    }
    sim.spawn_object("YACNST", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("YAREFN", "Russians", 10, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("YAWEAP", "Russians", 14, 6, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let yarefn_idx = rules.object("YAREFN").unwrap().base_plan_type_index;
    let smart_tuning = BrainTuning {
        smart_macro: true,
        ..BrainTuning::default()
    };

    // With 1 YAREFN + 1 YAWEAP and no SMIN in production, SmartMacro scales YAREFN even with low cash.
    let mut state_idle = CommanderState::default();
    think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut state_idle,
        Dice::new(1),
        true,
    );
    assert_eq!(
        state_idle.wanted_building,
        Some(yarefn_idx),
        "SmartMacro=yes scales Yuri Slave Miners when no SMIN is queued in War Factory"
    );

    // Once War Factory is actively producing SMIN, SmartMacro skips requesting a concurrent YAREFN.
    let smin_id = sim.interner().get("SMIN").unwrap();
    sim.production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(owner, ProductionCategory::Vehicle, smin_id, 1, 1500);
    let mut state_busy = CommanderState::default();
    think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut state_busy,
        Dice::new(1),
        true,
    );
    assert_eq!(
        state_busy.wanted_building, None,
        "SmartMacro=yes avoids double-queuing YAREFN while War Factory is already building SMIN"
    );
}

#[test]
fn expand_bases_coastal_mcv_relocation_and_naval_reopen() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::world::FrameEffects;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[General]\nShipyard=NAYARD\nBaseUnit=SMCV\nAINavalYardAdjacency=12\n\
         [AI]\nBuildConst=NACNST\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\n\
         [BuildingTypes]\n0=NACNST\n1=NAYARD\n2=NAREFN\n3=NAWEAP\n\
         [VehicleTypes]\n0=SMCV\n\
         [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nUndeploysInto=SMCV\nTechLevel=1\n\
         [NAYARD]\nStrength=1500\nCost=1000\nOwner=Americans,Russians\nPrerequisite=NACNST\nNaval=yes\nWaterBound=yes\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [NAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [SMCV]\nStrength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\nDeploysInto=NACNST\nTechLevel=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    flood(
        &mut sim,
        &rules,
        64,
        (0..64).flat_map(|y| (44..64).map(move |x| (x, y))),
    );
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.set_base_center_for_test(Some((10, 20)));
        crate::sim::commander_bridge::fixtures::forbid_naval(house);
    }
    {
        let mut start = sim.clone();
        let truck = start.spawn_object("SMCV", "Russians", 24, 20, 0, &rules).unwrap();
        let profiles = model::Profiles::new(start.interner(), &rules);
        let mut state = CommanderState::default();
        state.army.land_reach = Some(false);
        let tuning = BrainTuning { expand_bases: true, next_gen: true, ..Default::default() };
        let groups = think(&start, &rules, &profiles, &tuning, owner, &mut state, Dice::new(1), true);
        assert!(groups.iter().flatten().any(|e| matches!(e.payload,
            Command::Move { entity_id, target_rx, .. } if entity_id == truck && target_rx > 24
        )), "{groups:?}");
    }
    let inland_yard = sim
        .spawn_object("NACNST", "Russians", 10, 20, 0, &rules)
        .unwrap();
    assert_eq!(sim.houses()[&owner].build_const_order(), &[inland_yard]);
    assert!(
        !army::expand::yard_can_build_naval(&sim, &rules, owner),
        "inland Construction Yard is too far from water to build a Naval Yard"
    );

    // An MCV inland on a water map drives toward the coast instead of deploying inland.
    let mcv_far = sim
        .spawn_object("SMCV", "Russians", 24, 20, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        expand_bases: true,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    state.army.land_reach = Some(false);
    let groups = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    let moved_east = groups.iter().flatten().any(|env| {
        matches!(
            env.payload,
            Command::Move {
                entity_id,
                target_rx,
                ..
            } if entity_id == mcv_far && target_rx > 24
        )
    });
    assert!(
        moved_east,
        "inland MCV should drive east toward the shoreline: {:?}",
        groups
    );

    // Once near the coast, the MCV deploys into a coastal Construction Yard.
    let mcv_coast = sim
        .spawn_object("SMCV", "Russians", 38, 20, 0, &rules)
        .unwrap();
    let mut coast_state = CommanderState::default();
    coast_state.army.land_reach = Some(false);
    let coast_groups = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut coast_state,
        Dice::new(1),
        true,
    );
    let deployed = coast_groups.iter().flatten().any(|env| {
        matches!(
            env.payload,
            Command::DeployMcv { entity_id } if entity_id == mcv_coast
        )
    });
    assert!(
        deployed,
        "coastal MCV within Naval Yard range should deploy: {:?}",
        coast_groups
    );

    // After a coastal yard stands, find_naval_base_placement succeeds and
    // run_vera_commanders re-enables naval production.
    let _coastal_yard = sim
        .spawn_object("NACNST", "Russians", 38, 30, 0, &rules)
        .unwrap();
    let site = crate::sim::commander_bridge::naval_base_placement(&sim, &rules, owner);
    assert!(
        site.is_some_and(|(x, _)| x >= 44),
        "coastal yard should unlock a water Naval Yard site: {:?}",
        site
    );
    assert!(!sim.houses()[&owner].ai_production().naval_allowed());
    let mut effects = FrameEffects::default();
    run_vera_commanders(&mut sim, &rules, &mut effects);
    assert!(
        sim.houses()[&owner].ai_production().naval_allowed(),
        "run_vera_commanders should lift forbid_naval once a coastal yard can place a Naval Yard"
    );

    // Original AI ignores the second yard and preserves native first-yard-only placement.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .play_ai_profile(AiProfile::Original, &rules, 0, 0);
    let orig_site = crate::sim::commander_bridge::naval_base_placement(&sim, &rules, owner);
    assert_eq!(
        orig_site, None,
        "Original AI must keep native first-yard-only naval placement"
    );
}

/// An inland base on a water map wants a coastal MCV (`ExpandBases=`), but
/// its MCV needs a service depot as the retail MCVs do (`Prerequisite=` war
/// factory and depot), and the base plan leaves the depot out
/// (`AIBuildThis=no`).
fn depot_arena() -> (RuleSet, Simulation, InternedId) {
    depot_arena_with_ore(&[])
}

/// [`depot_arena`] with a 5x5 ore field around each of `fields`, played by
/// the selectable VERA AI when there is ore.
fn depot_arena_with_ore(fields: &[(u16, u16)]) -> (RuleSet, Simulation, InternedId) {
    depot_arena_with(fields, false)
}

/// [`depot_arena_with_ore`], with a `BuildPower=` plant type when `power`.
fn depot_arena_with(fields: &[(u16, u16)], power: bool) -> (RuleSet, Simulation, InternedId) {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nShipyard=NAYARD\nBaseUnit=SMCV\nAINavalYardAdjacency=12\n\
         [AI]\nBuildConst=NACNST\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\n{}\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\n\
         [BuildingTypes]\n0=NACNST\n1=NAYARD\n2=NAREFN\n3=NAWEAP\n4=NADEPT\n{}\
         [VehicleTypes]\n0=SMCV\n\
         [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nUndeploysInto=SMCV\nTechLevel=1\n\
         [NAYARD]\nStrength=1500\nCost=1000\nOwner=Americans,Russians\nPrerequisite=NACNST\nNaval=yes\nWaterBound=yes\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [NAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [NADEPT]\nStrength=800\nCost=800\nOwner=Americans,Russians\nPrerequisite=NACNST\nUnitRepair=yes\nAIBuildThis=no\nTechLevel=1\n\
         [SMCV]\nStrength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\nPrerequisite=NAWEAP,NADEPT\nDeploysInto=NACNST\nTechLevel=1\n{}{}",
        if power { "BuildPower=NAPOWR\n" } else { "" },
        if power { "5=NAPOWR\n" } else { "" },
        if power {
            "[NAPOWR]\nStrength=750\nCost=800\nOwner=Americans,Russians\nPrerequisite=NACNST\nAIBuildThis=yes\nTechLevel=1\nPower=200\n"
        } else {
            ""
        },
        if fields.is_empty() {
            String::new()
        } else {
            crate::sim::tiberium::test_support::tiberium_rules_text()
        }
    )))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    flood(
        &mut sim,
        &rules,
        64,
        (0..64).flat_map(|y| (44..64).map(move |x| (x, y))),
    );
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        // The refinery site search reads `RefineryAtOre=` from the house's
        // profile: with ore, the selectable VERA AI's.
        let profile = if fields.is_empty() {
            AiProfile::Vera
        } else {
            AiProfile::Adaptive
        };
        house.play_ai_profile(profile, &rules, 0, 0);
        house.set_base_center_for_test(Some((10, 20)));
        house.economy_mut_for_test().set_credits_for_test(20_000);
        crate::sim::commander_bridge::fixtures::forbid_naval(house);
    }
    for (name, x, y) in [
        ("NACNST", 10, 20),
        ("NAWEAP", 14, 26),
        ("NAREFN", 4, 14),
        ("NAREFN", 4, 26),
    ] {
        sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap();
    }
    for &(fx, fy) in fields {
        crate::sim::commander_bridge::fixtures::place_ore(
            &mut sim,
            (fy - 2..=fy + 2).flat_map(|y| (fx - 2..=fx + 2).map(move |x| (x, y))),
        );
    }
    (rules, sim, owner)
}

/// One think of the depot arena's commander.
fn depot_think(
    rules: &RuleSet,
    sim: &Simulation,
    owner: InternedId,
    tuning: &BrainTuning,
) -> CommanderState {
    let profiles = model::Profiles::new(sim.interner(), rules);
    let mut state = CommanderState::default();
    state.army.land_reach = Some(false);
    think(
        sim,
        rules,
        &profiles,
        tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    state
}

#[test]
fn next_gen_prepares_the_depot_without_an_expansion_order() {
    use crate::sim::production::ProductionCategory;
    let (rules, mut sim, owner) = depot_arena();
    let tuning = BrainTuning {
        next_gen: true,
        expand_bases: false,
        mcv_prerequisites: true,
        ..Default::default()
    };
    let depot = rules.building_type_index("NADEPT").unwrap();
    let state = depot_think(&rules, &sim, owner, &tuning);
    assert_eq!(state.wanted_building, Some(depot));
    assert!(state.plan.unit.is_empty());
    let original = BrainTuning {
        next_gen: false,
        ..tuning.clone()
    };
    assert_ne!(
        depot_think(&rules, &sim, owner, &original).wanted_building,
        Some(depot)
    );
    let yard = sim.houses()[&owner].build_const_order()[0];
    sim.spawn_object("NADEPT", "Russians", 16, 16, 0, &rules)
        .unwrap();
    sim.despawn_entity_for_test(yard);
    let replacement = depot_think(&rules, &sim, owner, &tuning);
    let index = rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "SMCV")
        .unwrap();
    assert_eq!(replacement.plan.reserve, 3000);
    assert_eq!(replacement.plan.unit.first(), Some(&index));

    // With no income, saving more than the cash on hand cannot help.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .set_credits_for_test(1500);
    assert_eq!(depot_think(&rules, &sim, owner, &tuning).plan.reserve, 0);
    let mcv = sim.interner().get("SMCV").unwrap();
    sim.production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(owner, ProductionCategory::Vehicle, mcv, 1, 850);
    let building = depot_think(&rules, &sim, owner, &tuning);
    assert_eq!(building.plan.reserve, 850);
    assert!(!building.plan.unit.contains(&index));
}

#[test]
fn yard_replacement_waits_for_a_queued_mcv_even_without_early_expansion() {
    use crate::sim::production::ProductionCategory;
    let (rules, mut sim, owner, mcv, tank) = early_expansion_arena();
    let yard = sim.houses()[&owner].build_const_order()[0];
    sim.despawn_entity_for_test(yard);
    let tuning = BrainTuning {
        next_gen: true,
        ..Default::default()
    };
    let stalled = early_expansion_think(&rules, &sim, owner, &tuning, None);
    assert_eq!(stalled.plan.reserve, 0);
    assert!(stalled.plan.unit.contains(&tank));
    let vehicle = sim.interner().get("HTNK").unwrap();
    let yard_vehicle = sim.interner().get("SMCV").unwrap();
    let factories = sim.production_mut_for_test().factories_mut();
    factories.test_enqueue_kernel(owner, ProductionCategory::Vehicle, vehicle, 1, 900);
    factories.test_enqueue_kernel(owner, ProductionCategory::Vehicle, yard_vehicle, 2, 3000);
    let state = early_expansion_think(&rules, &sim, owner, &tuning, None);
    assert!(!state.plan.unit.contains(&mcv));
    assert_eq!(state.plan.reserve, 3000);
}

/// A commander that wants an MCV its player may not build builds the
/// missing service depot first (`McvPrerequisites=`), then the MCV. Without
/// the key it waits for an MCV that never comes.
#[test]
fn mcv_prerequisites_builds_the_missing_depot_first_then_the_mcv() {
    let (rules, mut sim, owner) = depot_arena();
    let depot = rules.building_type_index("NADEPT").unwrap();
    let mcv = rules
        .type_array_ids(crate::rules::object_type::ObjectCategory::Vehicle)
        .iter()
        .position(|id| id == "SMCV")
        .unwrap() as i32;
    let tuning = BrainTuning {
        expand_bases: true,
        mcv_prerequisites: true,
        ..BrainTuning::default()
    };
    let state = depot_think(&rules, &sim, owner, &tuning);
    assert_eq!(
        state.wanted_building,
        Some(depot),
        "it wants the depot its MCV lacks"
    );
    assert!(!state.plan.unit.contains(&mcv), "no MCV before its depot");

    // Without the key: neither the depot nor the MCV.
    let off = BrainTuning {
        expand_bases: true,
        ..BrainTuning::default()
    };
    let state = depot_think(&rules, &sim, owner, &off);
    assert_ne!(state.wanted_building, Some(depot));
    assert!(!state.plan.unit.contains(&mcv));

    // With its depot standing, its war factory builds the MCV.
    sim.spawn_object("NADEPT", "Russians", 16, 16, 0, &rules)
        .unwrap();
    let state = depot_think(&rules, &sim, owner, &tuning);
    assert_ne!(state.wanted_building, Some(depot));
    assert!(
        state.plan.unit.contains(&mcv),
        "with its depot standing it builds the MCV: {:?}",
        state.plan.unit
    );
}

/// With `RefineriesPerField=` and `McvPrerequisites=` both on, the refinery
/// for an ore field no refinery of it serves comes first, then the depot its
/// MCV lacks; both go ahead of tech.
#[test]
fn a_field_refinery_goes_ahead_of_the_depot_its_mcv_lacks() {
    let field = (24, 20);
    let (rules, mut sim, owner) = depot_arena_with_ore(&[field]);
    let depot = rules.building_type_index("NADEPT").unwrap();
    let refinery = rules.building_type_index("NAREFN").unwrap();
    let both = BrainTuning {
        expand_bases: true,
        mcv_prerequisites: true,
        refinery_at_ore: true,
        refineries_per_field: true,
        ..BrainTuning::default()
    };
    assert_eq!(
        depot_think(&rules, &sim, owner, &both).wanted_building,
        Some(refinery),
        "the open field's refinery first"
    );
    let no_field = BrainTuning {
        refineries_per_field: false,
        ..both.clone()
    };
    assert_eq!(
        depot_think(&rules, &sim, owner, &no_field).wanted_building,
        Some(depot),
        "RefineriesPerField=no: the depot"
    );
    // Once a refinery serves the field, the depot.
    sim.spawn_object("NAREFN", "Russians", field.0 - 1, field.1 + 3, 0, &rules)
        .unwrap();
    assert_eq!(
        depot_think(&rules, &sim, owner, &both).wanted_building,
        Some(depot),
        "the field has its refinery: the depot next"
    );
}

/// With `PowerMargin=` on as well, a power plant short of the spare power it
/// keeps goes ahead of both the open field's refinery and the depot its MCV
/// lacks.
#[test]
fn spare_power_goes_ahead_of_a_field_refinery_and_the_depot_its_mcv_lacks() {
    let field = (24, 20);
    let (rules, mut sim, owner) = depot_arena_with(&[field], true);
    let plant = rules.building_type_index("NAPOWR").unwrap();
    let refinery = rules.building_type_index("NAREFN").unwrap();
    let depot = rules.building_type_index("NADEPT").unwrap();
    sim.spawn_object("NAPOWR", "Russians", 16, 14, 0, &rules)
        .unwrap();
    // 20 spare of the 95 (a quarter of its drain) it keeps.
    let short_of_spare = |sim: &mut Simulation| {
        let mut power = crate::sim::power_system::PowerState::default();
        power.set_total_output_for_test(400);
        power.set_total_drain_for_test(380);
        sim.power_states_mut_for_test().insert(owner, power);
    };
    short_of_spare(&mut sim);
    let all = BrainTuning {
        expand_bases: true,
        mcv_prerequisites: true,
        refinery_at_ore: true,
        refineries_per_field: true,
        power_margin: true,
        ..BrainTuning::default()
    };
    assert_eq!(
        depot_think(&rules, &sim, owner, &all).wanted_building,
        Some(plant),
        "the spare power first"
    );
    let no_margin = BrainTuning {
        power_margin: false,
        ..all.clone()
    };
    assert_eq!(
        depot_think(&rules, &sim, owner, &no_margin).wanted_building,
        Some(refinery),
        "PowerMargin=no: the open field's refinery"
    );
    // The field has its refinery: the spare power still goes ahead of the
    // depot.
    sim.spawn_object("NAREFN", "Russians", field.0 - 1, field.1 + 3, 0, &rules)
        .unwrap();
    short_of_spare(&mut sim);
    assert_eq!(
        depot_think(&rules, &sim, owner, &all).wanted_building,
        Some(plant),
        "the spare power ahead of the depot"
    );
    assert_eq!(
        depot_think(&rules, &sim, owner, &no_margin).wanted_building,
        Some(depot),
        "PowerMargin=no: the depot"
    );
}

/// `mcv_prerequisite` names the first entry of the MCV's `Prerequisite=` not
/// on the map, and nothing once the MCV may be built; the depot's site is
/// forgiven with the other wanted buildings'.
#[test]
fn mcv_prerequisite_is_the_first_missing_entry() {
    let (rules, mut sim, owner) = depot_arena();
    let depot = rules.building_type_index("NADEPT").unwrap();
    let view = view::View {
        formation: Default::default(),
        frame: 600,
        owner,
        enemies: Vec::new(),
        own: Vec::new(),
        allies: Vec::new(),
        seen: Vec::new(),
        base_center: (10, 20),
        starts: Vec::new(),
        map_size: (64, 64),
        tech: Vec::new(),
        neutral_garrisons: Vec::new(),
        huts: Vec::new(),
    };
    assert_eq!(mcv_prerequisite(&sim, &rules, &view), Some(depot));
    assert!(mcv_prerequisite_buildings(&rules).contains(&depot));
    sim.spawn_object("NADEPT", "Russians", 16, 16, 0, &rules)
        .unwrap();
    assert_eq!(mcv_prerequisite(&sim, &rules, &view), None);
}

#[test]
fn expand_bases_requests_ore_mcv_and_places_refinery_at_rich_yard() {
    use crate::rules::terrain_rules::LandType;
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[General]\nBaseUnit=SMCV\n\
         [AI]\nBuildConst=NACNST\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\nAIBaseSpacing=1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=NACNST\n1=NAREFN\n2=NAWEAP\n\
         [VehicleTypes]\n0=SMCV\n1=HTNK\n\
         [Warheads]\n0=AP\n\
         [NACNST]\nStrength=1000\nCost=2500\nSight=8\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [NAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [SMCV]\nStrength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\nDeploysInto=NACNST\nTechLevel=1\n\
         [HTNK]\nStrength=400\nCost=900\nSpeed=6\nSight=6\nOwner=Americans,Russians\nPrimary=Cannon\nTechLevel=1\n\
         [Cannon]\nDamage=90\nROF=60\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    let mut terrain = sim.resolved_terrain().unwrap().clone();
    // Remote rich ore field around (48, 32): 8x8 = 64 ore cells; zero ore near home (10, 32).
    for y in 28..36 {
        for x in 44..52 {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            cell.land_type = LandType::Tiberium.as_index();
            cell.base_land_type = LandType::Tiberium.as_index();
        }
    }
    sim.install_resolved_terrain_for_new_map(terrain);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test().set_binary_frame_for_test(16_000);

    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.set_base_center_for_test(Some((10, 32)));
        crate::sim::commander_bridge::fixtures::anchor_base_plan(house, (10, 32));
        house.economy_mut().add_credits(4_500);
    }
    sim.spawn_object("NACNST", "Russians", 10, 32, 0, &rules)
        .unwrap();
    sim.spawn_object("NAWEAP", "Russians", 14, 32, 0, &rules)
        .unwrap();
    for i in 0..10u16 {
        sim.spawn_object("HTNK", "Russians", 8 + i, 26, 0, &rules)
            .unwrap();
    }

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let mut army_state = army::ArmyState::default();
    army_state.ore.push((48, 32));
    let memory = view::Memory::default();
    assert!(
        army::expand::wants_expansion_mcv(
            &sim,
            &view,
            &memory,
            &rules,
            &army_state,
            true,
            0,
            1,
            1,
            false,
            false,
            4_500,
            9_000,
            &BrainTuning::default(),
        ),
        "rich remote ore field with low home ore and healthy army/credits should request an expansion MCV"
    );

    // Once the 2nd Construction Yard stands beside the remote ore field, a new
    // Refinery site is placed near the ore-rich expansion yard, not the depleted main base.
    sim.spawn_object("NACNST", "Russians", 40, 32, 0, &rules)
        .unwrap();
    let refn_ty = rules.object("NAREFN").unwrap();
    let vera_site =
        crate::sim::commander_bridge::fixtures::base_building_site(&sim, &rules, owner, refn_ty);
    assert_ne!(
        vera_site,
        (0, 0),
        "VERA commander should find a Refinery site"
    );
    let dist_to_expansion =
        (i32::from(vera_site.0) - 40).abs() + (i32::from(vera_site.1) - 32).abs();
    let dist_to_home = (i32::from(vera_site.0) - 10).abs() + (i32::from(vera_site.1) - 32).abs();
    assert!(
        dist_to_expansion < dist_to_home,
        "Refinery should place near the ore-rich expansion yard (40,32), got {:?}",
        vera_site
    );

    // Original AI keeps placing Refineries around the original base center.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .play_ai_profile(AiProfile::Original, &rules, 0, 0);
    let orig_site =
        crate::sim::commander_bridge::fixtures::base_building_site(&sim, &rules, owner, refn_ty);
    assert_ne!(orig_site, (0, 0));
    let orig_dist_home = (i32::from(orig_site.0) - 10).abs() + (i32::from(orig_site.1) - 32).abs();
    let orig_dist_exp = (i32::from(orig_site.0) - 40).abs() + (i32::from(orig_site.1) - 32).abs();
    assert!(
        orig_dist_home < orig_dist_exp,
        "Original AI must keep placing Refineries around the main base center, got {:?}",
        orig_site
    );
}

#[test]
fn expand_bases_packed_up_conyard_drives_past_16_cells_to_coast_without_looping() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[General]\nShipyard=NAYARD\nBaseUnit=SMCV\nAINavalYardAdjacency=10\n\
         [AI]\nBuildConst=NACNST\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\n\
         [BuildingTypes]\n0=NACNST\n1=NAYARD\n2=NAREFN\n3=NAWEAP\n\
         [VehicleTypes]\n0=SMCV\n\
         [NACNST]\nStrength=1000\nCost=2500\nSight=8\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nUndeploysInto=SMCV\nTechLevel=1\n\
         [NAYARD]\nStrength=1500\nCost=1000\nOwner=Americans,Russians\nPrerequisite=NACNST\nNaval=yes\nWaterBound=yes\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [NAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [SMCV]\nStrength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\nDeploysInto=NACNST\nTechLevel=1\n",
    ))
    .unwrap();
    // Water starts at x=40; the packed-up ConYard MCV stands at (18, 20) — 22 cells
    // from water (> START_MCV_COAST_MAX_DIST=16, <= UNDEPLOY_COAST_MAX_DIST=35).
    // With NAREFN + NAWEAP standing, the MCV must drive east to the coast instead of
    // re-deploying inland in a loop.
    let mut sim = rival_arena_with_size(&rules, 5, 64);
    flood(
        &mut sim,
        &rules,
        64,
        (0..64).flat_map(|y| (40..64).map(move |x| (x, y))),
    );
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.set_base_center_for_test(Some((18, 20)));
    }
    sim.spawn_object("NAREFN", "Russians", 14, 24, 0, &rules)
        .unwrap();
    sim.spawn_object("NAWEAP", "Russians", 22, 24, 0, &rules)
        .unwrap();
    let mcv = sim
        .spawn_object("SMCV", "Russians", 18, 20, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        expand_bases: true,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    state.army.land_reach = Some(false);
    let groups = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert!(
        !groups
            .iter()
            .flatten()
            .any(|env| matches!(env.payload, Command::DeployMcv { entity_id } if entity_id == mcv)),
        "packed-up ConYard 22 cells from shore must not re-deploy inland: {:?}",
        groups
    );
    let moved_east = groups.iter().flatten().any(|env| {
        matches!(
            env.payload,
            Command::Move {
                entity_id,
                target_rx,
                ..
            } if entity_id == mcv && target_rx > 18
        )
    });
    assert!(
        moved_east,
        "packed-up ConYard should drive east toward the coast: {:?}",
        groups
    );
}

#[test]
fn expand_bases_waterless_map_bails_and_strategy_spares_live_mcv() {
    use crate::rules::rule_policy::RulePolicy;
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::mission::MissionType;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::FrameEffects;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[General]\nShipyard=NAYARD\nBaseUnit=SMCV\nAINavalYardAdjacency=12\n\
         [AI]\nBuildConst=NACNST\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\n\
         [BuildingTypes]\n0=NACNST\n1=NAYARD\n\
         [VehicleTypes]\n0=SMCV\n\
         [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [NAYARD]\nStrength=1500\nCost=1000\nOwner=Americans,Russians\nPrerequisite=NACNST\nNaval=yes\nWaterBound=yes\nFactory=UnitType\nTechLevel=1\n\
         [SMCV]\nStrength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\nDeploysInto=NACNST\nTechLevel=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 6, 48);
    sim.session_mut_for_test().install_admission(
        ScenarioGameMode::Skirmish,
        None,
        RulePolicy::stock_campaign().with_runs_ai_strategy(true),
    );
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.set_base_center_for_test(Some((16, 16)));
    }
    let mcv = sim
        .spawn_object("SMCV", "Russians", 16, 16, 0, &rules)
        .unwrap();

    // All-land map with no water zone: coastal_mcv_site returns None immediately.
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let yard_ty = rules.object("NACNST").unwrap();
    assert_eq!(
        army::expand::coastal_mcv_site(
            &sim,
            &view,
            &rules,
            None,
            Some(mcv),
            yard_ty,
            (16, 16),
            45,
            None,
            false,
        ),
        None
    );

    // Past the initial 900-frame state-3 hold, with 0 buildings and a live MCV under
    // ExpandBases=yes, update_strategy must NOT fire All_To_Hunt (which would hijack
    // the MCV into deploying inland).
    sim.session_mut_for_test().set_binary_frame_for_test(1_000);
    let mut effects = FrameEffects::default();
    crate::sim::commander_bridge::fixtures::update_strategy(&mut sim, &rules, owner, &mut effects);
    assert!(
        !sim.houses()[&owner].strategy_emergency().all_to_hunt_bias(),
        "ExpandBases=yes with a live MCV must not trigger no_factory all_to_hunt"
    );
    assert_ne!(
        sim.entities().mission(mcv).unwrap().queued().known(),
        Some(MissionType::Hunt),
        "ExpandBases=yes starting MCV must not be hijacked by house_strategy all_to_hunt"
    );

    // Original AI keeps native no_factory -> all_to_hunt behavior unchanged.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .play_ai_profile(AiProfile::Original, &rules, 0, 0);
    sim.session_mut_for_test().set_binary_frame_for_test(1_500);
    crate::sim::commander_bridge::fixtures::update_strategy(&mut sim, &rules, owner, &mut effects);
    assert!(
        sim.houses()[&owner].strategy_emergency().all_to_hunt_bias(),
        "Original AI must keep native no_factory all_to_hunt bias"
    );
    assert_eq!(
        sim.entities().mission(mcv).unwrap().queued().known(),
        Some(MissionType::Hunt),
        "Original AI must keep native no_factory all_to_hunt behavior"
    );
}

#[test]
fn multi_tactics_is_gated_by_profile_and_ini_and_roundtrips_state() {
    assert!(
        !BrainTuning::default().multi_tactics,
        "BrainTuning::default() must keep MultiTactics off for legacy saves and default configs"
    );
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::empty()).unwrap();
    assert!(
        rules.vera_ai().brain_tuning().multi_tactics,
        "built-in vera_ai.ini must enable MultiTactics=yes for Brutal VERA AI"
    );

    // Older serialized CommanderState JSON without new MultiTactics fields must deserialize cleanly.
    let default_state = CommanderState::default();
    let json = serde_json::to_string(&default_state).unwrap();
    let roundtrip: CommanderState = serde_json::from_str(&json).unwrap();
    assert_eq!(default_state, roundtrip);

    // Populated MultiTactics state (using existing hunt + raiders fields, zero
    // ArmyState wire-layout change) roundtrips and produces deterministic hashes.
    let mut populated = CommanderState::default();
    populated.army.hunt = Some(groups::Hunt {
        units: vec![1, 2, 3],
        target: 99,
        cell: (40, 20),
        frame: 500,
    });
    populated.army.hunt_fails.push(((40, 20), 2300));
    populated.army.raiders.insert(7, 88);
    populated.army.raiders.insert(8, 88);
    populated.army.raiders.insert(9, 88);
    let json2 = serde_json::to_string(&populated).unwrap();
    let back: CommanderState = serde_json::from_str(&json2).unwrap();
    assert_eq!(populated, back);
}

#[test]
fn multi_tactics_iron_curtain_shields_armor_and_spares_friendly_infantry() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::superweapon::SuperWeaponInstance;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nSide=Nod\n[Americans]\nSide=GDI\n\
         [SuperWeaponTypes]\n0=IronCurtainSpecial\n\
         [IronCurtainSpecial]\nType=IronCurtain\nRechargeTime=1\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=80\nROF=40\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=APOC\n\
         [APOC]\nStrength=800\nCost=1750\nSpeed=4\nPrimary=Gun\n\
         [InfantryTypes]\n0=E2\n\
         [E2]\nStrength=125\nCost=100\nSpeed=4\nPrimary=Gun\n\
         [BuildingTypes]\n0=NACNST\n1=GAPOWR\n\
         [NACNST]\nStrength=1000\nCost=2500\nConstructionYard=yes\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(48, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);

    let owner = sim.interner().get("Russians").unwrap();
    let enemy = sim.interner().get("Americans").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.set_base_center_for_test(Some((10, 10)));
    }
    let ic_id = sim.interner().get("IronCurtainSpecial").unwrap();
    let mut ic = SuperWeaponInstance::new(ic_id, owner, 0);
    ic.set_is_active_for_test(true);
    ic.set_is_ready_for_test(true);
    crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, ic_id, ic);

    let _yard = sim
        .spawn_object("NACNST", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let t1 = sim
        .spawn_object("APOC", "Russians", 24, 24, 0, &rules)
        .unwrap();
    let t2 = sim
        .spawn_object("APOC", "Russians", 25, 24, 0, &rules)
        .unwrap();
    let e_powr = sim
        .spawn_object("GAPOWR", "Americans", 30, 24, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };

    // Case 1: Friendly infantry standing inside the 3x3 box MUST block Iron Curtain.
    let inf = sim
        .spawn_object("E2", "Russians", 24, 25, 0, &rules)
        .unwrap();
    let mut state = CommanderState::default();
    state.army.mode = army::Mode::Advance;
    state.army.target = Some(e_powr);
    state.army.target_cell = (30, 24);
    state.army.wave = vec![t1, t2];
    state.memory.objects.insert(
        e_powr,
        view::Remembered {
            owner: enemy,
            type_id: sim.interner().get("GAPOWR").unwrap(),
            cell: (30, 24),
            hp: 600,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let groups_with_inf = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert!(
        !groups_with_inf
            .iter()
            .flatten()
            .any(|env| matches!(env.payload, Command::LaunchSuperWeapon { .. })),
        "Iron Curtain must NEVER fire on a 3x3 cell containing friendly infantry"
    );

    // Case 2: Remove the friendly infantry -> Iron Curtain fires on the advancing Apocalypse pair!
    sim.entities_mut_for_test().remove(inf);
    let groups_clear = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert!(
        groups_clear.iter().flatten().any(|env| matches!(
            env.payload,
            Command::LaunchSuperWeapon { sw_type_id, .. } if sw_type_id == ic_id
        )),
        "Iron Curtain must fire on advancing heavy armor once friendly infantry is clear"
    );

    // Case 3: Wasm DOMAIN_SUPER_WEAPONS claim suppresses commander superweapon launch.
    assert_eq!(
        sim.claim_for_test(
            "Russians",
            vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS as u8,
            &rules
        ),
        vera20k_wasm_ext_abi::Status::Ok
    );
    let groups_wasm = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert!(
        !groups_wasm
            .iter()
            .flatten()
            .any(|env| matches!(env.payload, Command::LaunchSuperWeapon { .. })),
        "Wasm DOMAIN_SUPER_WEAPONS claim must suppress commander superweapon launches"
    );
}

#[test]
fn multi_tactics_chronosphere_drops_friendly_armor_and_sinks_enemy_tanks() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::superweapon::SuperWeaponInstance;
    use crate::sim::world::FrameEffects;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\n\
         [SuperWeaponTypes]\n0=Dummy0\n1=Dummy1\n2=Dummy2\n3=ChronoSphereSpecial\n4=ChronoWarpSpecial\n\
         [Dummy0]\nType=NoEffect\n[Dummy1]\nType=NoEffect\n[Dummy2]\nType=NoEffect\n\
         [ChronoSphereSpecial]\nType=ChronoSphere\nRechargeTime=1\nPreClick=yes\n\
         [ChronoWarpSpecial]\nType=ChronoWarp\nRechargeTime=1\nPostClick=yes\nPreDependent=ChronoSphere\n\
         [Warheads]\n0=AP\n1=Siege\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=80\nROF=40\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=100\nCost=200\nSpeed=4\nPrimary=Gun\n\
         [VehicleTypes]\n0=MTNK\n1=APOC\n2=LANCE\n\
         [LANCE]\nStrength=200\nCost=1200\nSpeed=5\nPrimary=Beam\n\
         [Beam]\nDamage=100\nRange=10\nROF=100\nWarhead=Siege\n\
         [Siege]\nVerses=100%,100%,100%,75%,50%,50%,200%,200%,200%,100%,100%\n\
         [MTNK]\nStrength=400\nCost=900\nSpeed=7\nSight=12\nPrimary=Gun\n\
         [APOC]\nStrength=800\nCost=1750\nSpeed=4\nPrimary=Gun\n\
         [BuildingTypes]\n0=GACNST\n1=NACNST\n\
         [GACNST]\nStrength=1000\nCost=2500\nConstructionYard=yes\n\
         [NACNST]\nStrength=1000\nCost=2500\nConstructionYard=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(48, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);

    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.set_base_center_for_test(Some((10, 10)));
    }
    let sphere_id = sim.interner().get("ChronoSphereSpecial").unwrap();
    let warp_id = sim.interner().get("ChronoWarpSpecial").unwrap();
    let arm_chrono = |sim: &mut Simulation| {
        for sw_id in [sphere_id, warp_id] {
            let mut inst = SuperWeaponInstance::new(sw_id, owner, 0);
            inst.set_is_active_for_test(true);
            inst.set_is_ready_for_test(true);
            crate::sim::commander_bridge::fixtures::insert_super_weapon(sim, owner, sw_id, inst);
        }
    };
    arm_chrono(&mut sim);

    let _own_yard = sim
        .spawn_object("GACNST", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let t1 = sim
        .spawn_object("MTNK", "Americans", 14, 14, 0, &rules)
        .unwrap();
    let _t2 = sim
        .spawn_object("MTNK", "Americans", 15, 14, 0, &rules)
        .unwrap();
    let _t3 = sim
        .spawn_object("MTNK", "Americans", 14, 15, 0, &rules)
        .unwrap();
    let e_yard = sim
        .spawn_object("NACNST", "Russians", 28, 28, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    state.memory.explored_width = 7;
    state.memory.explored = vec![u64::MAX; 4];
    state.memory.objects.insert(
        e_yard,
        view::Remembered {
            owner: enemy,
            type_id: sim.interner().get("NACNST").unwrap(),
            cell: (28, 28),
            hp: 1000,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );

    // Case A: Friendly infantry inside the 3x3 source box MUST refuse friendly Chrono drop.
    let inf = sim
        .spawn_object("E1", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let groups_with_inf = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert!(
        !groups_with_inf
            .iter()
            .flatten()
            .any(|env| matches!(env.payload, Command::LaunchSuperWeapon { .. })),
        "Chronosphere must NEVER warp a 3x3 box containing friendly infantry"
    );

    // Case B: Remove friendly infantry -> emits [ChronoSphere, ChronoWarp] AND live execution succeeds!
    sim.entities_mut_for_test().remove(inf);
    let groups = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    let sw_launches: Vec<(InternedId, (u16, u16))> = groups
        .iter()
        .flatten()
        .filter_map(|env| match env.payload {
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } => Some((sw_type_id, (target_rx, target_ry))),
            _ => None,
        })
        .collect();
    assert_eq!(
        sw_launches.len(),
        2,
        "Chronosphere must emit both ChronoSphere and ChronoWarp commands"
    );
    assert_eq!(sw_launches[0].0, sphere_id);
    assert_eq!(sw_launches[1].0, warp_id);
    assert_eq!(
        state.army.raiders.len(),
        3,
        "Chrono-dropped tanks must be tracked in state.army.raiders"
    );

    // Prove live same-frame two-step execution through apply_house_order_groups!
    let mut effects = FrameEffects::default();
    sim.apply_house_order_groups(groups, &rules, &mut effects);
    assert!(
        !sim.super_weapons()
            .get(&owner)
            .and_then(|sws| sws.get(&sphere_id))
            .is_some_and(|inst| inst.is_ready()),
        "ChronoSphereSpecial must discharge when ChronoSphere + ChronoWarp execute in sequence"
    );
    assert!(
        sim.entities()
            .get(t1)
            .is_some_and(crate::sim::commander_bridge::fixtures::in_chrono_warp),
        "warped friendly tank must enter active chrono_warp state"
    );

    // Case C: Enemy armor water-sink when explored water exists and enemy armor cluster is visible.
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        48,
        (0..48).flat_map(|y| (36..48).map(move |x| (x, y))),
    );
    arm_chrono(&mut sim);
    let _spotter = sim
        .spawn_object("MTNK", "Americans", 20, 12, 0, &rules)
        .unwrap();
    let _e1 = sim
        .spawn_object("APOC", "Russians", 22, 16, 0, &rules)
        .unwrap();
    let _e2 = sim
        .spawn_object("APOC", "Russians", 23, 16, 0, &rules)
        .unwrap();
    let mut sink_state = CommanderState::default();
    sink_state.memory.explored_width = 7;
    sink_state.memory.explored = vec![u64::MAX; 4];
    let sink_groups = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut sink_state,
        Dice::new(2),
        true,
    );
    let sink_launches: Vec<(InternedId, (u16, u16))> = sink_groups
        .iter()
        .flatten()
        .filter_map(|env| match env.payload {
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } => Some((sw_type_id, (target_rx, target_ry))),
            _ => None,
        })
        .collect();
    assert_eq!(
        sink_launches.len(),
        2,
        "Chrono-sink must emit sphere + warp"
    );
    assert_eq!(sink_launches[0].0, sphere_id);
    assert_eq!(sink_launches[1].0, warp_id);
    assert!(
        sink_launches[1].1.0 >= 36,
        "Chrono-sink destination {:?} must lie in deep water (x >= 36)",
        sink_launches[1].1
    );
    // A delegated factory does not own the vehicles that have left it.
    assert_eq!(
        sim.claim_for_test("Americans", vera20k_wasm_ext_abi::DOMAIN_PRODUCTION as u8, &rules),
        vera20k_wasm_ext_abi::Status::Ok
    );
    let gun = sim.spawn_object("LANCE", "Americans", 11, 16, 0, &rules).unwrap();
    let mut charging = SuperWeaponInstance::new(sphere_id, owner, 0);
    charging.set_is_active_for_test(true);
    charging.set_charge_start_tick_for_test(0);
    charging.set_charge_duration_for_test(5000);
    crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, sphere_id, charging);
    let mut staging = CommanderState::default();
    staging.army.warp_plan = Some(crate::sim::commander_state::WarpPlan {
        eta: 5000, review: u32::MAX, net: 6000, striker: sim.interner().get("LANCE"), cover: None,
    });
    let active = BrainTuning { next_gen: true, multi_tactics: true, ..Default::default() };
    think(&sim, &rules, &profiles, &active, owner, &mut staging, Dice::new(2), true);
    assert!(staging.army.warp_plan.is_some());
    assert!(staging.army.orders.get(&gun).is_some_and(|o| army::superweapons::staging(o, 0)));
}

#[test]
fn multi_tactics_production_boosts_siege_under_pressure_and_queues_spy() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n1=Snap\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Snap]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nMakesDisguise=yes\n\
         [ShortGun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [LongPrism]\nDamage=100\nROF=45\nRange=10\nWarhead=AP\nProjectile=SHELL\n\
         [MakeupKit]\nDamage=1\nROF=100\nRange=-2\nWarhead=Snap\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [InfantryTypes]\n0=E1\n1=SPY\n\
         [E1]\nStrength=100\nCost=200\nSpeed=4\nOwner=Americans\nPrerequisite=GAPILE\nTechLevel=1\nPrimary=ShortGun\n\
         [SPY]\nStrength=100\nCost=1000\nSpeed=4\nOwner=Americans\nPrerequisite=GAPILE\nTechLevel=1\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nPermaDisguise=yes\nPrimary=MakeupKit\n\
         [VehicleTypes]\n0=MTNK\n1=SREF\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nOwner=Americans\nPrerequisite=GAWEAP\nTechLevel=1\nPrimary=ShortGun\n\
         [SREF]\nStrength=180\nCost=1200\nSpeed=4\nOwner=Americans\nPrerequisite=GAWEAP\nTechLevel=1\nPrimary=LongPrism\n\
         [BuildingTypes]\n0=GAPILE\n1=GAWEAP\n2=ATESLA\n3=GAPOWR\n\
         [GAPILE]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Americans\nTechLevel=1\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nOwner=Americans\nTechLevel=1\n\
         [ATESLA]\nStrength=600\nCost=1500\nIsBaseDefense=yes\nPrimary=ShortGun\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\nSpyable=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(3000);
    }
    sim.spawn_object("GAPILE", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.spawn_object("GAWEAP", "Americans", 14, 10, 0, &rules)
        .unwrap();
    for i in 0..4u16 {
        sim.spawn_object("MTNK", "Americans", 10 + i, 14, 0, &rules)
            .unwrap();
    }

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = production::Factories::of(&view, &profiles, &rules, &sim);
    let tesla = sim.interner().get("ATESLA").unwrap();
    let tesla_p = profiles.get(tesla).unwrap();
    let mut enemy_static = model::Force::default();
    for _ in 0..4 {
        enemy_static.add(tesla, tesla_p, tesla_p.hp);
    }
    let mtnk = sim.interner().get("MTNK").unwrap();
    let mtnk_p = profiles.get(mtnk).unwrap();
    let mut enemy_units = model::Force::default();
    enemy_units.add(mtnk, mtnk_p, mtnk_p.hp);
    let mut enemy_all = enemy_units.clone();
    enemy_all.merge(&enemy_static);

    let situation = production::Situation {
        enemy: enemy_all,
        enemy_units,
        enemy_static,
        land_reach: true,
        balance: true,
        siege_pressure: true,
        wants_spy: true,
        ..production::Situation::default()
    };
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let (plan, _) = production::plan(
        &sim, &rules, &view, &profiles, &factories, &situation, &tuning,
    );
    // Spy (index 1 in InfantryTypes) must be in the lead infantry slot.
    assert_eq!(
        plan.infantry.first().copied(),
        Some(1),
        "Spy must be queued first when wants_spy"
    );
    assert!(plan.lead[2] >= 1);
    // Long-range Prism Tank (index 1 in VehicleTypes) must be preferred against heavy static defenses.
    assert_eq!(
        plan.unit.first().copied(),
        Some(1),
        "siege_pressure must prioritize long-range Prism Tank against heavy base defenses"
    );
}

#[test]
fn multi_tactics_disabled_preserves_spy_classification_and_skips_unbuildable_spy() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    // Retail MakeupKit has Damage=1 and Verses=100%, so without MultiTactics=yes
    // SPY stays Kind::Infantry; with MultiTactics=yes View::read maps it to Kind::Other.
    // Russians cannot build Owner=Americans SPY, so wants_spy must not bypass InfantryCredits.
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [MakeupKit]\nDamage=1\nROF=100\nRange=-2\nWarhead=AP\nProjectile=SHELL\n\
         [Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [InfantryTypes]\n0=E1\n1=SPY\n\
         [E1]\nStrength=100\nCost=200\nSpeed=4\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAPILE\nPrimary=Gun\n\
         [SPY]\nStrength=100\nCost=1000\nSpeed=4\nTechLevel=1\nOwner=Americans\nPrerequisite=GAPILE\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nPrimary=MakeupKit\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=400\nCost=900\nSpeed=7\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=Gun\n\
         [BuildingTypes]\n0=GAPILE\n1=GAWEAP\n2=GAPOWR\n\
         [GAPILE]\nStrength=600\nCost=500\nFactory=InfantryType\nTechLevel=1\nOwner=Russians\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nTechLevel=1\nOwner=Americans,Russians\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\nSpyable=yes\nTechLevel=1\nOwner=Americans,Russians\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 36);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let allies = sim.interner().get("Americans").unwrap();
    let russians = sim.interner().get("Russians").unwrap();
    for h in [allies, russians] {
        if let Some(house) = sim.houses_mut_for_test().get_mut(&h) {
            house.set_country_for_test(Some(h));
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
            house.economy_mut().add_credits(1600);
        }
    }
    let spy_id = sim
        .spawn_object("SPY", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);

    let view_off = view::View::read(&sim, &rules, &profiles, allies, false, false).unwrap();
    assert_eq!(
        view_off.own.iter().find(|u| u.id == spy_id).unwrap().kind,
        model::Kind::Infantry,
        "MultiTactics=no must keep SPY as Kind::Infantry"
    );
    let view_on = view::View::read(&sim, &rules, &profiles, allies, false, true).unwrap();
    assert_eq!(
        view_on.own.iter().find(|u| u.id == spy_id).unwrap().kind,
        model::Kind::Other,
        "MultiTactics=yes must classify own SPY as Kind::Other"
    );

    // MultiTactics=no think must leave hunt and raiders untouched.
    let mut state_off = CommanderState::default();
    let tuning_off = BrainTuning::default();
    assert!(!tuning_off.multi_tactics);
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &tuning_off,
        allies,
        &mut state_off,
        Dice::new(1),
        true,
    );
    assert!(
        state_off.army.hunt.is_none() && state_off.army.raiders.is_empty(),
        "MultiTactics=no must leave hunt and raiders empty"
    );

    // Russians cannot build Owner=Americans SPY: even with MultiTactics=yes,
    // inside the periodic Spy window (frame 4500), known spyable enemy GAPOWR,
    // army >= 5000, and money=1600 (< InfantryCredits=2000), wants_spy must be
    // false so infantry queue waits for InfantryCredits.
    sim.session_mut_for_test().set_binary_frame_for_test(4500);
    sim.spawn_object("GAPILE", "Russians", 20, 20, 0, &rules)
        .unwrap();
    sim.spawn_object("GAWEAP", "Russians", 24, 20, 0, &rules)
        .unwrap();
    for i in 0..7u16 {
        sim.spawn_object("MTNK", "Russians", 20 + i, 24, 0, &rules)
            .unwrap();
    }
    sim.spawn_object("GAPOWR", "Americans", 12, 12, 0, &rules)
        .unwrap();
    // A barracks shared by both countries could train the spy.
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(&sim, &rules, russians);
    assert!(!roster.can_build(&sim, &rules, rules.object("SPY").unwrap()));
    assert!(roster.can_build(&sim, &rules, rules.object("E1").unwrap()));
    let mut state_ru = CommanderState::default();
    let tuning_on = BrainTuning {
        multi_tactics: true,
        infantry_credits: 2000,
        ..BrainTuning::default()
    };
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &tuning_on,
        russians,
        &mut state_ru,
        Dice::new(1),
        true,
    );
    assert!(
        state_ru.plan.infantry.is_empty(),
        "non-Allied house unable to build SPY must not bypass InfantryCredits via wants_spy"
    );
}

#[test]
fn wants_tech_engineer_skips_unreachable_and_shunned_tech() {
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::pathfinding::{LandType, PathGrid, test_support::ZoneGrid};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n0=ENGINEER\n\
         [BuildingTypes]\n0=GAPILE\n1=CAOILD\n\
         [ENGINEER]\nStrength=75\nCost=500\nSpeed=4\nOwner=Americans,Russians\nPrerequisite=GAPILE\nEngineer=yes\nTechLevel=1\n\
         [GAPILE]\nStrength=600\nCost=500\nOwner=Americans,Russians\nFactory=InfantryType\nSight=50\nTechLevel=1\n\
         [CAOILD]\nStrength=1000\nCapturable=yes\nNeedsEngineer=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 91, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    // Split the 64x64 map with a full vertical cliff at x=31..=32 so x<31 and x>32
    // are disconnected Infantry zones.
    let (w, h) = (64u16, 64u16);
    let mut cells = Vec::with_capacity(usize::from(w) * usize::from(h));
    for y in 0..h {
        for x in 0..w {
            let mut cell = ResolvedTerrainCell::clear_for_test(x, y);
            let cliff = x == 31 || x == 32;
            cell.zone_type = if cliff {
                zone_class::IMPASSABLE
            } else {
                zone_class::GROUND
            };
            cell.land_type = if cliff {
                LandType::Rock.as_index()
            } else {
                LandType::Clear.as_index()
            };
            cell.ground_walk_blocked = cliff;
            cells.push(cell);
        }
    }
    let terrain = ResolvedTerrainGrid::from_cells(w, h, cells);
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&path_grid, &terrain, &[], w, h);
    *sim.resolved_terrain_mut_for_test() = Some(terrain);
    *sim.zone_grid_mut_for_test() = Some(zones.into());

    let owner = sim.interner().get("Americans").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(1_000);
    }
    sim.spawn_object("GAPILE", "Americans", 12, 12, 0, &rules)
        .unwrap();
    // Unreachable oil derrick on the far side of the cliff (distance 28 <= 65, but different zone).
    sim.spawn_object("CAOILD", "Russians", 40, 12, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        smart_macro: true,
        infantry_credits: 5_000, // high so only wants_engineer bypasses it
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    let eng_idx = rules
        .type_array_index(
            crate::rules::object_type::ObjectCategory::Infantry,
            "ENGINEER",
        )
        .unwrap();
    assert!(
        !state.plan.infantry.contains(&eng_idx),
        "unreachable tech building across cliff must not trigger engineer production"
    );

    // Add a reachable oil derrick on the home side: now wants_tech_engineer queues ENGINEER.
    let home_oil = sim
        .spawn_object("CAOILD", "Russians", 20, 12, 0, &rules)
        .unwrap();
    let mut state_reach = CommanderState::default();
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state_reach,
        Dice::new(1),
        true,
    );
    assert!(
        state_reach.plan.infantry.contains(&eng_idx),
        "reachable safe tech building must trigger engineer production"
    );

    // The second engineer should still be ordered for a second site, but
    // the first one in production and the next in line already cover both.
    let mut queued = sim.clone();
    let ty = sim.interner().get("ENGINEER").unwrap();
    let category = crate::sim::production::ProductionCategory::Infantry;
    let requested = |sim: &Simulation| {
        let mut state = CommanderState::default();
        let options = BrainTuning {
            next_gen: true,
            smart_macro: true,
            infantry_credits: 5_000,
            ..Default::default()
        };
        let _ = think(
            sim,
            &rules,
            &profiles,
            &options,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        state.plan.infantry.contains(&eng_idx)
    };
    assert!(requested(&queued));
    assert!(
        queued
            .production_mut_for_test()
            .factories_mut()
            .test_enqueue_kernel(owner, category, ty, 1, 500)
    );
    assert_eq!(supply::orders(&queued, owner).count(), 1);
    assert!(!requested(&queued));
    queued
        .spawn_object("CAOILD", "Russians", 25, 15, 0, &rules)
        .unwrap();
    assert!(requested(&queued));
    queued
        .production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(owner, category, ty, 2, 500);
    assert_eq!(supply::orders(&queued, owner).count(), 2);
    assert!(!requested(&queued));

    // Once that tech building is shunned (hut_fails), engineer production stops again.
    state_reach.army.hut_fails.push((home_oil, 0));
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut state_reach,
        Dice::new(1),
        true,
    );
    assert!(
        !state_reach.plan.infantry.contains(&eng_idx),
        "shunned tech building must not trigger engineer production"
    );
}

#[test]
fn ares_commanders_know_distant_tech_and_starts_without_exploration() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [VehicleTypes]\n0=SCOUT\n[BuildingTypes]\n0=CAOILD\n\
         [SCOUT]\nStrength=100\nSpeed=7\nSight=30\nOwner=Americans,Russians\n\
         [CAOILD]\nStrength=1000\nCapturable=yes\nNeedsEngineer=yes\n",
    ))
    .unwrap();
    rules.set_ares_for_test(true);
    let mut sim = rival_arena_with_size(&rules, 11, 128);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(128, 128);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    sim.spawn_object("SCOUT", "Americans", 59, 59, 0, &rules)
        .unwrap();
    sim.spawn_object("CAOILD", "Russians", 80, 80, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut memory = view::Memory::default();
    for frame in [50, 100] {
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        let mut view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        assert_eq!(view.tech.len(), 1);
        view.starts = vec![(59, 59), (84, 73), (88, 59)];
        view.remember(&mut memory);
        assert!(memory.start_seen((84, 73)));
        assert!(memory.start_seen((88, 59)));
        assert!(memory.is_explored((79, 79)));
        assert!(memory.is_explored((80, 80)));
    }
}

#[test]
fn commander_uses_distant_tech_through_fog_and_cancels_the_trip_when_it_is_gone() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n0=E1\n1=ENGINEER\n\
         [BuildingTypes]\n0=GAPILE\n1=CAOILD\n2=GAP\n\
         [E1]\nStrength=100\nCost=100\nSpeed=4\nSight=6\nOwner=Americans,Russians\n\
         [ENGINEER]\nStrength=75\nCost=500\nSpeed=4\nSight=4\nOwner=Americans,Russians\nEngineer=yes\n\
         [GAPILE]\nStrength=600\nCost=500\nSight=6\nOwner=Americans,Russians\nFactory=InfantryType\n\
         [CAOILD]\nStrength=1000\nCapturable=yes\nNeedsEngineer=yes\n\
         [GAP]\nStrength=300\nGapGenerator=yes\nGapRadiusInCells=5\nPowered=no\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 92, 64);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
    }
    sim.spawn_object("GAPILE", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let oil_id = sim
        .spawn_object("CAOILD", "Russians", 36, 10, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut memory = view::Memory::default();

    for (frame, fog) in [(50, false), (500, true)] {
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = fog;
        let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        assert_eq!(view.tech, vec![(oil_id, (36, 10))]);
        view.remember(&mut memory);
        assert!(memory.is_explored((36, 10)));
    }

    let eng_id = sim
        .spawn_object("ENGINEER", "Americans", 12, 10, 0, &rules)
        .unwrap();
    // A nearer target must not hijack a trip already in progress.
    let _oil2_id = sim
        .spawn_object("CAOILD", "Russians", 14, 10, 0, &rules)
        .unwrap();
    let mut fog_state = CommanderState::default();
    fog_state.memory = memory;
    fog_state.army.hut_trips.insert(
        eng_id,
        army::HutTrip {
            hut: oil_id,
            cell: (36, 10),
            since: 100,
            nearest: 24 * 24,
            nearer_at: 100,
        },
    );
    let tuning = BrainTuning::default();
    let groups = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut fog_state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        fog_state.army.hut_trips.get(&eng_id).map(|t| t.hut),
        Some(oil_id),
        "the engineer keeps its objective"
    );
    assert!(groups.iter().flatten().any(|env| matches!(
        env.payload,
        Command::Move { entity_id, .. } if entity_id == eng_id
    ) || matches!(
        env.payload,
        Command::CaptureBuilding { engineer_id, .. } if engineer_id == eng_id
    )));

    sim.entities_mut_for_test().remove(oil_id);
    sim.session_mut_for_test().set_binary_frame_for_test(600);
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut fog_state,
        Dice::new(1),
        true,
    );
    assert_ne!(
        fog_state.army.hut_trips.get(&eng_id).map(|t| t.hut),
        Some(oil_id),
        "the engineer no longer travels to a destroyed site"
    );
}

#[test]
fn map_wide_loss_reports_respect_sales_morphs_and_mind_control() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::combat::{KillCallback, KillSource};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::world::UninitContext;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[AI]\nBuildRefinery=YAREFN\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [InfantryTypes]\n0=SLAV\n\
         [SLAV]\nStrength=125\nCost=10\nSpeed=4\nOwner=Americans\nSlaved=yes\nDontScore=yes\n\
         [VehicleTypes]\n0=MTNK\n1=SMIN\n2=AMCV\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nSight=8\nOwner=Americans,Russians\nPrimary=Gun\n\
         [SMIN]\nStrength=1000\nCost=1500\nSpeed=4\nSight=5\nOwner=Americans\nHarvester=yes\nResourceGatherer=yes\nDeploysInto=YAREFN\n\
         [AMCV]\nStrength=1000\nCost=3000\nSpeed=4\nSight=6\nOwner=Americans\nDeploysInto=GACNST\n\
         [BuildingTypes]\n0=GAPILE\n1=YAREFN\n2=GACNST\n3=GAGAP\n\
         [GAPILE]\nStrength=500\nCost=500\nSight=8\nOwner=Americans,Russians\n\
         [YAREFN]\nStrength=1000\nCost=1500\nSight=5\nOwner=Americans\nRefinery=yes\nUndeploysInto=SMIN\n\
         [GACNST]\nStrength=1000\nCost=2500\nSight=6\nOwner=Americans\nConstructionYard=yes\n\
         [GAGAP]\nStrength=600\nCost=1000\nSight=5\nPower=-100\nOwner=Americans\nGapGenerator=yes\nGapRadiusInCells=8\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 73, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let enemy = sim.interner().get("Americans").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        assert!(house.plays_commander());
    }
    let profiles = model::Profiles::new(sim.interner(), &rules);
    assert!(
        profiles
            .get(sim.interner().get("YAREFN").unwrap())
            .is_some_and(|p| p.mobile_refinery),
        "YAREFN must be classified as mobile_refinery"
    );

    // Observer at (20, 20) with Sight=8 and an advancing wave tank at (22, 20).
    let _observer = sim
        .spawn_object("GAPILE", "Russians", 20, 20, 0, &rules)
        .unwrap();
    let wave_tank = sim
        .spawn_object("MTNK", "Russians", 22, 20, 0, &rules)
        .unwrap();
    {
        let cmd = sim
            .houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .vera_commander_mut()
            .unwrap();
        cmd.army.mode = army::Mode::Advance;
        cmd.army.wave = vec![wave_tank];
        cmd.army.progress_frame = 50;
    }

    let remember_once = |sim: &mut Simulation| {
        let mut memory = sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .clone();
        let view = view::View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        view.remember(&mut memory);
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .vera_commander_mut()
            .unwrap()
            .memory = memory;
    };

    // 1. Visible terminal kill via record_the_kill credits destroyed & destroyed_units,
    //    removes from memory.objects, updates advance progress_frame, and ignores duplicate calls.
    let tank1 = sim
        .spawn_object("MTNK", "Americans", 24, 20, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(100);
    remember_once(&mut sim);
    assert!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .objects
            .contains_key(&tank1)
    );

    sim.session_mut_for_test().set_binary_frame_for_test(115);
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        tank1,
        KillSource::Techno(Some(wave_tank)),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    // Second terminal callback on already-recorded victim must NOT double-credit.
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        tank1,
        KillSource::Techno(Some(wave_tank)),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    sim.entities_mut_for_test().remove(tank1);
    {
        let cmd = sim.houses()[&owner].vera_commander().unwrap();
        assert_eq!(
            cmd.memory.destroyed, 700,
            "visible terminal kill must credit once"
        );
        assert_eq!(cmd.memory.destroyed_units, 700);
        assert!(!cmd.memory.objects.contains_key(&tank1));
        assert_eq!(
            cmd.army.progress_frame, 115,
            "visible kill near advancing wave must refresh progress_frame"
        );
    }

    // 2. A remote loss counts but does not advance the attacking wave.
    let tank2 = sim
        .spawn_object("MTNK", "Americans", 27, 20, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(200);
    remember_once(&mut sim);
    crate::sim::commander_bridge::fixtures::put_world_xy(
        sim.entities_mut_for_test().get_mut(tank2).unwrap(),
        [50 * 256 + 128, 50 * 256 + 128],
    );
    sim.session_mut_for_test().set_binary_frame_for_test(210);
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        tank2,
        KillSource::Techno(None),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    sim.entities_mut_for_test().remove(tank2);
    sim.session_mut_for_test().set_binary_frame_for_test(230);
    remember_once(&mut sim);
    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .destroyed,
        1400,
        "the commander learned of the remote loss"
    );

    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .army
            .progress_frame,
        115
    );

    // 3. The satellite and gaps do not change the commander's loss reports.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_spy_sat_active_for_test(true);
    let _gap = sim
        .spawn_object("GAGAP", "Americans", 50, 50, 0, &rules)
        .unwrap();
    let tank_gapped = sim
        .spawn_object("MTNK", "Americans", 52, 50, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(260);
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        tank_gapped,
        KillSource::Techno(None),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    sim.entities_mut_for_test().remove(tank_gapped);
    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .destroyed,
        2100,
        "a gap does not suppress a loss report"
    );

    let tank_sat = sim
        .spawn_object("MTNK", "Americans", 10, 55, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(270);
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        tank_sat,
        KillSource::Techno(None),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    sim.entities_mut_for_test().remove(tank_sat);
    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .destroyed,
        2800,
        "un-gapped death under Spy Satellite must credit"
    );
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_spy_sat_active_for_test(false);

    // 4. Enemy MCV deploying in sight (removed without record_the_kill) -> ZERO fake +3000 credit.
    let mcv = sim
        .spawn_object("AMCV", "Americans", 25, 20, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(300);
    remember_once(&mut sim);
    sim.entities_mut_for_test().remove(mcv);
    let _cnst = sim
        .spawn_object("GACNST", "Americans", 25, 24, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(330);
    remember_once(&mut sim);
    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .destroyed,
        2800,
        "MCV deploying into ConYard must NOT fake-credit +3000 destroyed"
    );

    // 5. Real YAREFN kill next to enemy SLAVs and another SMIN -> MUST credit +1500!
    let _slav = sim
        .spawn_object("SLAV", "Americans", 23, 21, 0, &rules)
        .unwrap();
    let other_smin = sim
        .spawn_object("SMIN", "Americans", 24, 21, 0, &rules)
        .unwrap();
    let yarefn_real = sim
        .spawn_object("YAREFN", "Americans", 23, 22, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(400);
    remember_once(&mut sim);
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        yarefn_real,
        KillSource::Techno(Some(wave_tank)),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    sim.entities_mut_for_test().remove(yarefn_real);
    sim.session_mut_for_test().set_binary_frame_for_test(430);
    remember_once(&mut sim);
    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .destroyed,
        4300,
        "destroying a real YAREFN next to SLAVs/SMINs must credit +1500"
    );

    // 6. Real SMIN kill next to another YAREFN -> MUST credit +1500!
    let yarefn_pack = sim
        .spawn_object("YAREFN", "Americans", 16, 22, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(450);
    remember_once(&mut sim);
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        other_smin,
        KillSource::Techno(Some(wave_tank)),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    sim.entities_mut_for_test().remove(other_smin);
    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .destroyed,
        5800,
        "destroying a real SMIN near another YAREFN must credit +1500"
    );

    // 7. Packing up YAREFN -> SMIN (no record_the_kill): forgotten WITHOUT fake +1500 credit.
    sim.entities_mut_for_test().remove(yarefn_pack);
    sim.session_mut_for_test().set_binary_frame_for_test(480);
    remember_once(&mut sim);
    {
        let mem = &sim.houses()[&owner].vera_commander().unwrap().memory;
        assert_eq!(
            mem.destroyed, 5800,
            "packing up YAREFN without terminal kill must NOT fake-credit +1500"
        );
        assert!(!mem.objects.contains_key(&yarefn_pack));
    }

    // 8. Temporary mind-control (OwnerChange -> revert -> real kill): forgets while controlled
    //    WITHOUT crediting, then credits ONCE on actual death (zero double-counting).
    let tank_mc = sim
        .spawn_object("MTNK", "Americans", 23, 18, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(500);
    remember_once(&mut sim);
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        tank_mc,
        KillSource::Techno(None),
        KillCallback::OwnerChange,
        -1,
        UninitContext::new(&rules),
    );
    sim.entities_mut_for_test().change_owner(tank_mc, owner);
    sim.session_mut_for_test().set_binary_frame_for_test(530);
    remember_once(&mut sim);
    {
        let mem = &sim.houses()[&owner].vera_commander().unwrap().memory;
        assert_eq!(
            mem.destroyed, 5800,
            "temporary mind control must NOT permanently credit destroyed"
        );
        assert!(
            !mem.objects.contains_key(&tank_mc),
            "mind-controlled unit must be dropped from enemy memory while we control it"
        );
    }
    // Revert to enemy, then actually kill it -> credits +700 exactly once.
    sim.entities_mut_for_test().change_owner(tank_mc, enemy);
    sim.session_mut_for_test().set_binary_frame_for_test(560);
    remember_once(&mut sim);
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        tank_mc,
        KillSource::Techno(Some(wave_tank)),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    sim.entities_mut_for_test().remove(tank_mc);
    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .destroyed,
        6500,
        "reverted mind-controlled unit killed later must credit once"
    );

    // 9. Building sale (suppress_building_sale_loss) is skipped by witness_kill.
    let sold_rax = sim
        .spawn_object("GAPILE", "Americans", 16, 18, 0, &rules)
        .unwrap();
    crate::sim::commander_bridge::fixtures::suppress_building_sale_loss(
        sim.entities_mut_for_test().get_mut(sold_rax).unwrap(),
    );
    crate::sim::commander_bridge::fixtures::record_kill(
        &mut sim,
        sold_rax,
        KillSource::Techno(None),
        KillCallback::Terminal,
        -1,
        UninitContext::new(&rules),
    );
    assert_eq!(
        sim.houses()[&owner]
            .vera_commander()
            .unwrap()
            .memory
            .destroyed,
        6500,
        "building sale must be skipped by witness_kill"
    );
}

#[test]
fn smart_macro_superweapon_staging_and_reserve_rules() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[AI]\nBuildRefinery=YAREFN\nBuildWeapons=YAWEAP\nBuildRadar=NAPSIS\nBuildTech=YATECH\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nSide=ThirdSide\n[Americans]\nSide=GDI\n\
         [SuperWeaponTypes]\n0=GeneticMutatorSpecial\n1=PsychicDominatorSpecial\n2=ForceShieldSpecial\n3=PsychicRevealSpecial\n\
         [GeneticMutatorSpecial]\nType=GeneticConverter\nRechargeTime=5\n\
         [PsychicDominatorSpecial]\nType=PsychicDominator\nRechargeTime=10\n\
         [ForceShieldSpecial]\nType=ForceShield\nRechargeTime=5\n\
         [PsychicRevealSpecial]\nType=PsychicReveal\nRechargeTime=3\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [BuildingTypes]\n0=YACNST\n1=YAPOWR\n2=YAREFN\n3=YAWEAP\n4=NAPSIS\n5=YATECH\n6=YAGNTC\n7=YAPPET\n\
         [YACNST]\nStrength=1000\nCost=2500\nOwner=Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [YAPOWR]\nStrength=600\nCost=600\nPower=250\nOwner=Russians\nTechLevel=1\n\
         [YAREFN]\nStrength=900\nCost=1500\nOwner=Russians\nRefinery=yes\nUndeploysInto=SMIN\nTechLevel=1\n\
         [YAWEAP]\nStrength=1000\nCost=2000\nOwner=Russians\nFactory=UnitType\nTechLevel=1\n\
         [NAPSIS]\nStrength=600\nCost=1000\nOwner=Russians\nSuperWeapon=PsychicRevealSpecial\nTechLevel=1\n\
         [YATECH]\nStrength=600\nCost=2000\nOwner=Russians\nSuperWeapon=ForceShieldSpecial\nTechLevel=1\n\
         [YAGNTC]\nStrength=800\nCost=2500\nOwner=Russians\nPrerequisite=YATECH\nSuperWeapon=GeneticMutatorSpecial\nTechLevel=1\n\
         [YAPPET]\nStrength=1000\nCost=5000\nOwner=Russians\nPrerequisite=YATECH\nSuperWeapon=PsychicDominatorSpecial\nTechLevel=1\n\
         [VehicleTypes]\n0=SMIN\n1=LTNK\n\
         [SMIN]\nStrength=1000\nCost=1500\nSpeed=4\nOwner=Russians\nHarvester=yes\nResourceGatherer=yes\nDeploysInto=YAREFN\nTechLevel=1\n\
         [LTNK]\nStrength=400\nCost=1000\nSpeed=7\nOwner=Russians\nPrimary=Gun\nTechLevel=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 75, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .super_weapons = true;
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(6_000);
    }
    sim.spawn_object("YACNST", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("YAREFN", "Russians", 10, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("YAWEAP", "Russians", 14, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("NAPSIS", "Russians", 18, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("YATECH", "Russians", 22, 6, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let yagntc_idx = rules.object("YAGNTC").unwrap().base_plan_type_index;
    let yappet_idx = rules.object("YAPPET").unwrap().base_plan_type_index;
    let yapowr_idx = rules.object("YAPOWR").unwrap().base_plan_type_index;
    let yatech_idx = rules.object("YATECH").unwrap().base_plan_type_index;

    // 1. Tactical superweapons now include GeneticConverter (YAGNTC).
    assert_eq!(
        wanted_building(&sim, &rules, &view, false, true, true, true, false, 0),
        Some(yagntc_idx),
        "tactical superweapons must select GeneticConverter (YAGNTC)"
    );

    // 2. Once YAGNTC stands, offensive_superweapons=true selects YAPPET; false returns None.
    sim.spawn_object("YAGNTC", "Russians", 26, 6, 0, &rules)
        .unwrap();
    let view_with_gntc = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert_eq!(
        wanted_building(
            &sim,
            &rules,
            &view_with_gntc,
            false,
            true,
            true,
            true,
            false,
            0
        ),
        None,
        "offensive_superweapons=false must not stage YAPPET"
    );
    assert_eq!(
        wanted_building(
            &sim,
            &rules,
            &view_with_gntc,
            false,
            true,
            true,
            true,
            true,
            0
        ),
        Some(yappet_idx),
        "offensive_superweapons=true must stage YAPPET once Battle Lab stands"
    );

    // 3. plan.reserve under SmartMacro=yes:
    //    - 0 for superweapons (YAPPET), so War Factories never freeze for $5000.
    //    - 0 for non-power buildings (YATECH) when war_factories > 0, refineries >= first, army < 4000.
    //    - non-zero (cost) for power plants (YAPOWR) and when SmartMacro=no.
    let mut state = CommanderState::default();
    let smart_tuning = BrainTuning {
        smart_macro: true,
        ..BrainTuning::default()
    };
    let legacy_tuning = BrainTuning {
        smart_macro: false,
        ..BrainTuning::default()
    };

    crate::sim::commander_bridge::fixtures::set_ai_production(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        0,
        yappet_idx,
        true,
    );
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        state.plan().reserve,
        0,
        "SmartMacro must not reserve 5000 credits for a superweapon"
    );
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &legacy_tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        state.plan().reserve,
        5000,
        "SmartMacro=no preserves legacy full-cost reserve"
    );

    crate::sim::commander_bridge::fixtures::set_ai_production(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        0,
        yatech_idx,
        true,
    );
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        state.plan().reserve,
        0,
        "SmartMacro must not freeze combat production for non-power buildings while army < 4000"
    );

    crate::sim::commander_bridge::fixtures::set_ai_production(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        0,
        yapowr_idx,
        true,
    );
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        state.plan().reserve,
        600,
        "SmartMacro still reserves credits for power plants even when army < 4000"
    );

    // With standing army >= 4000 (5x LTNK = 5000), a Battle Lab with retail
    // SuperWeapon=ForceShieldSpecial STILL reserves its 2000 cost, whereas
    // true tactical/offensive superweapons (YAPPET/YAGNTC) still reserve 0.
    for i in 0..5u16 {
        sim.spawn_object("LTNK", "Russians", 6 + i, 12, 0, &rules)
            .unwrap();
    }
    crate::sim::commander_bridge::fixtures::set_ai_production(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        0,
        yatech_idx,
        true,
    );
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        state.plan().reserve,
        2000,
        "SmartMacro must keep reserving credits for retail Battle Lab (ForceShield) once army >= 4000"
    );
    crate::sim::commander_bridge::fixtures::set_ai_production(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        0,
        yagntc_idx,
        true,
    );
    let _ = think(
        &sim,
        &rules,
        &profiles,
        &smart_tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    assert_eq!(
        state.plan().reserve,
        0,
        "SmartMacro must still reserve 0 for tactical superweapon (YAGNTC) even when army >= 4000"
    );
}

#[test]
fn siege_pressure_boosts_draining_flier_and_damps_non_building_support() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=ThirdSide\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n1=ChaosWH\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [ChaosWH]\nVerses=100%,100%,100%,100%,100%,0%,0%,0%,0%,0%,0%\n\
         [ShortGun]\nDamage=55\nROF=45\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [DiskLaser]\nDamage=75\nROF=55\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [DiskDrain]\nDamage=1\nROF=50\nRange=2\nWarhead=AP\nProjectile=SHELL\nDrainWeapon=yes\n\
         [ChaosGas]\nDamage=60\nROF=40\nRange=5\nWarhead=ChaosWH\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [InfantryTypes]\n0=INIT\n\
         [INIT]\nStrength=125\nCost=150\nSpeed=4\nOwner=Americans\nTechLevel=1\nPrimary=ShortGun\n\
         [VehicleTypes]\n0=LTNK\n1=DISK\n2=CAOS\n\
         [LTNK]\nStrength=300\nCost=700\nSpeed=7\nOwner=Americans\nTechLevel=1\nPrimary=ShortGun\n\
         [DISK]\nStrength=500\nCost=1750\nSpeed=8\nJumpJet=yes\nOwner=Americans\nTechLevel=1\nPrimary=DiskLaser\nSecondary=DiskDrain\n\
         [CAOS]\nStrength=250\nCost=600\nSpeed=7\nOwner=Americans\nTechLevel=1\nPrimary=ChaosGas\n\
         [BuildingTypes]\n0=YABRCK\n1=YAWEAP\n2=TESLA\n\
         [YABRCK]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Americans\nTechLevel=1\n\
         [YAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nOwner=Americans\nTechLevel=1\n\
         [TESLA]\nStrength=600\nCost=1500\nArmor=steel\nIsBaseDefense=yes\nPrimary=ShortGun\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 79, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(10_000);
    }
    sim.spawn_object("YABRCK", "Americans", 8, 8, 0, &rules)
        .unwrap();
    sim.spawn_object("YAWEAP", "Americans", 12, 8, 0, &rules)
        .unwrap();
    for i in 0..4u16 {
        sim.spawn_object("LTNK", "Americans", 8 + i, 12, 0, &rules)
            .unwrap();
    }

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let disk_id = sim.interner().get("DISK").unwrap();
    let caos_id = sim.interner().get("CAOS").unwrap();
    assert!(
        profiles
            .get(disk_id)
            .is_some_and(|p| p.drains_buildings && p.rate_vs_buildings() > 0)
    );
    assert!(
        profiles
            .get(caos_id)
            .is_some_and(|p| p.rate_vs_buildings() == 0 && !p.hits_air())
    );

    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = production::Factories::of(&view, &profiles, &rules, &sim);
    let tesla = sim.interner().get("TESLA").unwrap();
    let tesla_p = profiles.get(tesla).unwrap();
    let mut enemy_static = model::Force::default();
    for _ in 0..4 {
        enemy_static.add(tesla, tesla_p, tesla_p.hp);
    }
    let ltnk = sim.interner().get("LTNK").unwrap();
    let ltnk_p = profiles.get(ltnk).unwrap();
    let mut enemy_units = model::Force::default();
    enemy_units.add(ltnk, ltnk_p, ltnk_p.hp);
    let mut enemy_all = enemy_units.clone();
    enemy_all.merge(&enemy_static);

    let situation = production::Situation {
        enemy: enemy_all,
        enemy_units,
        enemy_static,
        land_reach: true,
        balance: true,
        siege_pressure: true,
        ..production::Situation::default()
    };
    let tuning = BrainTuning {
        smart_macro: true,
        multi_tactics: true,
        rich_infantry_credits: 3000,
        ..BrainTuning::default()
    };
    let (plan, _) = production::plan(
        &sim, &rules, &view, &profiles, &factories, &situation, &tuning,
    );
    let disk_idx = rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "DISK")
        .unwrap();
    let caos_idx = rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "CAOS")
        .unwrap();
    assert_eq!(
        plan.unit.first().copied(),
        Some(disk_idx),
        "siege_pressure against heavy static defenses must prioritize draining Floating Disc"
    );
    let disk_pos = plan.unit.iter().position(|&idx| idx == disk_idx).unwrap();
    let caos_pos = plan.unit.iter().position(|&idx| idx == caos_idx).unwrap();
    assert!(
        disk_pos < caos_pos,
        "non-building support (CAOS) must rank below siege-breaker DISK under siege_pressure"
    );

    // RichInfantryCredits bypass under SmartMacro=yes stops once infantry_share >= 45%.
    // Currently 4x LTNK = 2800. Spawn 20x INIT = 3000 -> infantry_share = 3000/5800 = 51%.
    for i in 0..20u16 {
        sim.spawn_object("INIT", "Americans", 10 + (i % 5), 14 + (i / 5), 0, &rules)
            .unwrap();
    }
    let view_inf = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let (plan_smart, _) = production::plan(
        &sim, &rules, &view_inf, &profiles, &factories, &situation, &tuning,
    );
    assert!(
        plan_smart.infantry.is_empty(),
        "SmartMacro must cap RichInfantryCredits bypass once infantry_share >= 45%"
    );
    let legacy_tuning = BrainTuning {
        smart_macro: false,
        rich_infantry_credits: 3000,
        ..BrainTuning::default()
    };
    let (plan_legacy, _) = production::plan(
        &sim,
        &rules,
        &view_inf,
        &profiles,
        &factories,
        &situation,
        &legacy_tuning,
    );
    assert!(
        !plan_legacy.infantry.is_empty(),
        "SmartMacro=no preserves legacy RichInfantryCredits bypass"
    );
}

/// The rival arena with a second computer, Germans, in its third house, and
/// its rules. [`seat_commander`] seats a house's Brutal commander.
fn commander_arena() -> (RuleSet, Simulation) {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseState;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n2=Germans\n[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSight=8\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 7);
    // A second computer, in the arena's third house.
    let germans = sim.interner_mut_for_test().intern("Germans");
    let mut house = HouseState::new(germans, 0, None, false, 0, 10);
    house.set_current_iq_for_test(rules.general.max_iq_levels);
    sim.houses_mut_for_test().register(house);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    (rules, sim)
}

/// Seats `owner`'s Brutal commander in its house, as the launch does.
fn seat_commander(sim: &mut Simulation, rules: &RuleSet, owner: InternedId) {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;

    let index = sim
        .houses()
        .order()
        .iter()
        .position(|&o| o == owner)
        .unwrap() as i32;
    let frame = sim.session().binary_frame() as i32;
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Vera, rules, index, frame);
}

fn think_frames(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> u32 {
    let tuning = sim.houses()[&owner]
        .ai_rules(rules)
        .vera_brain_tuning()
        .cloned()
        .unwrap_or_default();
    tuning.think_frames as u32
}

#[test]
fn a_commander_first_thinks_its_house_index_of_frames_on() {
    use crate::rules::vera_ai::AiProfile;

    crate::test_fixture::on_game_stack(|| {
        let (rules, mut sim) = commander_arena();
        let owner = sim.interner().get("Russians").unwrap();
        seat_commander(&mut sim, &rules, owner);
        let think = think_frames(&sim, &rules, owner) as i32;
        assert!(
            think > 7,
            "the cases below need a period of more than 7 frames"
        );
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        for (index, frame, first) in [
            (0, 0, 0),
            (1, 0, 1),
            (7, 100, 107),
            (think, 0, 0),
            (think + 1, 5, 6),
            (-1, 0, think - 1),
        ] {
            crate::sim::commander_bridge::fixtures::keep_team_ai(house);
            house.play_ai_profile(AiProfile::Vera, &rules, index, frame);
            assert_eq!(
                house.vera_commander().unwrap().next_think,
                first as u32,
                "house {index} seated at frame {frame}"
            );
        }
        // A commander already seated keeps its time.
        house.play_ai_profile(AiProfile::Vera, &rules, 3, 50);
        assert_eq!(
            house.vera_commander().unwrap().next_think,
            (think - 1) as u32
        );
    });
}

#[test]
fn a_matchs_commanders_think_on_frames_of_their_own_from_one_profile_table() {
    crate::test_fixture::on_game_stack(|| {
        let (rules, mut sim) = commander_arena();
        attach(&mut sim);
        let owners = [
            sim.interner().get("Russians").unwrap(),
            sim.interner().get("Germans").unwrap(),
        ];
        for owner in owners {
            seat_commander(&mut sim, &rules, owner);
        }
        let think = think_frames(&sim, &rules, owners[0]);
        let start = sim.session().binary_frame();
        let next =
            |sim: &Simulation, owner| sim.houses()[&owner].vera_commander().unwrap().next_think;
        // The frame of each think, from the next one it sets.
        let mut thought: [Vec<u32>; 2] = Default::default();
        let run = |sim: &mut Simulation, ticks: u32, thought: &mut [Vec<u32>; 2]| {
            for _ in 0..ticks {
                let before = owners.map(|owner| next(&*sim, owner));
                sim.advance_tick(&[], Some(&rules), None, None, 33);
                for (seen, (&owner, was)) in thought.iter_mut().zip(owners.iter().zip(before)) {
                    let now = next(&*sim, owner);
                    if now != was {
                        seen.push(now - think);
                    }
                }
            }
        };
        run(&mut sim, 2 * think + 3, &mut thought);
        // Russians in house 0 think at once, Germans in house 2 two frames on.
        assert_eq!(thought[0], [start, start + think, start + 2 * think]);
        let two_on: Vec<u32> = thought[0].iter().map(|frame| frame + 2).collect();
        assert_eq!(thought[1], two_on);
        assert_eq!(
            sim.commander_profiles_mut()
                .downcast_ref::<ProfilesCache>()
                .unwrap()
                .builds_for_test(),
            1,
            "every think takes the one table"
        );

        sim.interner_mut_for_test().intern("A NAME NO TYPE HAS");
        let mut later: [Vec<u32>; 2] = Default::default();
        run(&mut sim, think, &mut later);
        assert_eq!(later.map(|frames| frames.len()), [1, 1]);
        assert_eq!(
            sim.commander_profiles_mut()
                .downcast_ref::<ProfilesCache>()
                .unwrap()
                .builds_for_test(),
            1,
            "a name that names no type keeps the table"
        );
    });
}

#[test]
fn a_kept_profile_table_stands_while_its_rules_and_named_types_do() {
    use crate::sim::intern::StringInterner;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n1=E2\n[E1]\nStrength=125\n[E2]\nStrength=100\n",
    ))
    .unwrap();
    let mut interner = StringInterner::new();
    interner.intern("E1");
    let mut cache = ProfilesCache::default();
    // Whether a think's table profiles E1 and E2, and how many tables the
    // cache has built.
    let mut think = |interner: &StringInterner, rules: &RuleSet| {
        let kept = cache.take(interner, rules);
        let profiled = ["E1", "E2"].map(|name| {
            interner
                .get(name)
                .is_some_and(|id| kept.table.get(id).is_some())
        });
        cache.keep(kept);
        (profiled, cache.builds_for_test())
    };
    assert_eq!(think(&interner, &rules), ([true, false], 1));
    assert_eq!(think(&interner, &rules), ([true, false], 1), "nothing new");
    interner.intern("A NAME NO TYPE HAS");
    assert_eq!(
        think(&interner, &rules),
        ([true, false], 1),
        "a name that names no type keeps the table"
    );
    interner.intern("e2");
    assert_eq!(
        think(&interner, &rules),
        ([true, true], 2),
        "a type's name makes a new table"
    );
    assert_eq!(think(&interner, &rules), ([true, true], 2));
    let copy = interner.clone();
    assert_eq!(
        think(&copy, &rules),
        ([true, true], 3),
        "another interner makes a new table"
    );
    let other_rules = rules.clone().with_fresh_serial();
    assert_eq!(
        think(&copy, &other_rules),
        ([true, true], 4),
        "other rules make a new table"
    );
}

#[test]
fn air_drops_ini_default_and_state_roundtrip_and_lift_seats_production() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    // Built-in vera_ai.ini turns AirDrops=yes on while BrainTuning::default() stays false.
    assert!(!BrainTuning::default().air_drops);
    let empty_rules = RuleSet::from_ini(&IniFile::empty()).unwrap();
    assert!(
        empty_rules.vera_ai().brain_tuning().air_drops,
        "built-in vera_ai.ini must enable AirDrops=yes for Brutal VERA AI"
    );

    // Populated 3-lift AirDrops state roundtrips cleanly with zero wire-layout change.
    let mut state = CommanderState::default();
    state.army.lift_wanted = true;
    state.army.drop_fails.push(((42, 42), 9000));
    state.army.raiders.insert(501, 900);
    state.army.drops.push(army::Drop {
        lift: 1,
        passengers: vec![100, 101, 102, 103, 104],
        target: 900,
        landing: (48, 48),
        turns: vec![(16, 48), (48, 48)],
        leg: army::Leg::Ready,
        frame: 10_000,
    });
    let json = serde_json::to_string(&state).unwrap();
    let roundtrip: CommanderState = serde_json::from_str(&json).unwrap();
    assert_eq!(state, roundtrip);

    // Situation::lift_seats > 0 allows Barracks to train combat drop infantry
    // (never dogs/spies/engineers) even past INFANTRY_SHARE (25%) while < 50%.
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n1=SA\n2=DogWH\n3=HollowPoint\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SA]\nVerses=100%,100%,100%,75%,50%,50%,75%,50%,50%,50%,100%\n\
         [DogWH]\nVerses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [HollowPoint]\nVerses=100%,100%,100%,1%,1%,1%,1%,1%,1%,1%,1%\n\
         [BULLET]\nAG=yes\n\
         [GIGun]\nDamage=30\nROF=25\nRange=4\nWarhead=SA\nProjectile=BULLET\n\
         [SEALGun]\nDamage=60\nROF=20\nRange=5\nWarhead=SA\nProjectile=BULLET\n\
         [DogBite]\nDamage=100\nROF=20\nRange=1\nWarhead=DogWH\nProjectile=BULLET\n\
         [AWP]\nDamage=125\nROF=150\nRange=14\nWarhead=HollowPoint\nProjectile=BULLET\n\
         [TankGun]\nDamage=80\nROF=50\nRange=5\nWarhead=AP\nProjectile=BULLET\n\
         [InfantryTypes]\n0=E1\n1=GHOST\n2=ADOG\n3=SNIPE\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nSize=1\nTechLevel=1\nOwner=Americans\nPrerequisite=GAPILE\nPrimary=GIGun\n\
         [GHOST]\nStrength=125\nCost=1000\nSpeed=6\nSize=1\nTechLevel=1\nC4=yes\nOwner=Americans\nPrerequisite=GAPILE\nPrimary=SEALGun\n\
         [ADOG]\nStrength=100\nCost=200\nSpeed=8\nSize=1\nTechLevel=1\nOwner=Americans\nPrerequisite=GAPILE\nPrimary=DogBite\n\
         [SNIPE]\nStrength=125\nCost=600\nSpeed=4\nSize=1\nTechLevel=1\nOwner=Americans\nPrerequisite=GAPILE\nPrimary=AWP\n\
         [VehicleTypes]\n0=MTNK\n1=SHAD\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=TankGun\n\
         [SHAD]\nStrength=175\nCost=1000\nSpeed=14\nTechLevel=1\nJumpJet=yes\nLandable=yes\nPassengers=5\nSizeLimit=2\nPreventAttackMove=yes\nCanPassiveAquire=no\nOwner=Americans\nPrerequisite=GAWEAP\n\
         [BuildingTypes]\n0=GAPILE\n1=GAWEAP\n\
         [GAPILE]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Americans\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nOwner=Americans\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 95, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let e1_ty = sim.interner().get("E1").unwrap();
    let mtnk_ty = sim.interner().get("MTNK").unwrap();

    // Spawn GAPILE and GAWEAP through sim.spawn_object so prerequisite checks pass.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .add_credits(5_000);
    sim.spawn_object("GAPILE", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.spawn_object("GAWEAP", "Americans", 14, 10, 0, &rules)
        .unwrap();

    // Army: 15x E1 (3000) + 10x MTNK (7000) => infantry_share = 30% (>= 25% INFANTRY_SHARE, < 50%).
    let mut own_units = Vec::new();
    for i in 0..15u64 {
        own_units.push(view::Own {
            id: 100 + i,
            type_id: e1_ty,
            kind: model::Kind::Infantry,
            cell: (10, 11),
            hp: 125,
            mission: None,
            in_team: false,
            category: crate::map::entities::EntityCategory::Infantry,
            ammo_full: true,
            airborne: false,
            on_bridge: false,
            passengers: 0,
            cargo: Vec::new(),
            docked: false,
            deployed: false,
            deploy_transitioning: false,
            disguised_as_enemy: false,
            invulnerable: false,
        });
    }
    for i in 0..10u64 {
        own_units.push(view::Own {
            id: 200 + i,
            type_id: mtnk_ty,
            kind: model::Kind::Vehicle,
            cell: (12, 11),
            hp: 300,
            mission: None,
            in_team: false,
            category: crate::map::entities::EntityCategory::Unit,
            ammo_full: true,
            airborne: false,
            on_bridge: false,
            passengers: 0,
            cargo: Vec::new(),
            docked: false,
            deployed: false,
            deploy_transitioning: false,
            disguised_as_enemy: false,
            invulnerable: false,
        });
    }
    let test_view = view::View {
        formation: Default::default(),
        frame: 10_000,
        owner,
        enemies: Vec::new(),
        own: own_units,
        allies: Vec::new(),
        seen: Vec::new(),
        base_center: (10, 10),
        starts: Vec::new(),
        map_size: (48, 48),
        tech: Vec::new(),
        neutral_garrisons: Vec::new(),
        huts: Vec::new(),
    };
    let mut enemy_force = model::Force::default();
    let mtnk_p = profiles.get(mtnk_ty).unwrap();
    for _ in 0..5 {
        enemy_force.add(mtnk_ty, mtnk_p, mtnk_p.hp);
    }
    let factories = production::Factories {
        barracks: 1,
        war_factories: 1,
        ..Default::default()
    };
    let tuning = BrainTuning {
        air_drops: true,
        rich_infantry_credits: 0,
        ..BrainTuning::default()
    };
    let sit_no_seats = production::Situation {
        enemy: enemy_force.clone(),
        enemy_units: enemy_force.clone(),
        land_reach: true,
        lift_seats: 0,
        ..Default::default()
    };
    let (plan_no_seats, _) = production::plan(
        &sim,
        &rules,
        &test_view,
        &profiles,
        &factories,
        &sit_no_seats,
        &tuning,
    );
    assert!(
        !plan_no_seats.unit.is_empty(),
        "war factory must be able to build vehicles in this test"
    );
    assert!(
        plan_no_seats.infantry.is_empty(),
        "without lift_seats, infantry past 25% share should wait while vehicles can build"
    );

    let sit_with_seats = production::Situation {
        enemy: enemy_force.clone(),
        enemy_units: enemy_force,
        land_reach: true,
        lift_seats: 8,
        lift_wanted: true,
        ..Default::default()
    };
    let (plan_with_seats, _) = production::plan(
        &sim,
        &rules,
        &test_view,
        &profiles,
        &factories,
        &sit_with_seats,
        &tuning,
    );
    assert!(
        !plan_with_seats.infantry.is_empty(),
        "with lift_seats > 0, Barracks must train combat drop infantry"
    );
    // Index 2 is ADOG and 3 is SNIPE in [InfantryTypes]; neither may be
    // selected for combat drop seats.
    assert!(
        !plan_with_seats.infantry.contains(&2) && !plan_with_seats.infantry.contains(&3),
        "ADOG and SNIPE must never be selected by lift_seats combat drop training: {:?}",
        plan_with_seats.infantry
    );
    // Index 1 is SHAD in [VehicleTypes]; lift_wanted must place it in lead slot.
    assert_eq!(plan_with_seats.unit.first().copied(), Some(1));

    // Also verify InfantryCredits (1200) does NOT stall Barracks when lift_seats > 0:
    // set credits to 600 (< 1200) so infantry_waits triggers.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(600);
    let low_cash_tuning = BrainTuning {
        infantry_credits: 1200,
        ..tuning
    };
    let (plan_low_no_seats, _) = production::plan(
        &sim,
        &rules,
        &test_view,
        &profiles,
        &factories,
        &sit_no_seats,
        &low_cash_tuning,
    );
    assert!(
        plan_low_no_seats.infantry.is_empty(),
        "without lift_seats, money < InfantryCredits must hold Barracks"
    );
    let (plan_low_with_seats, _) = production::plan(
        &sim,
        &rules,
        &test_view,
        &profiles,
        &factories,
        &sit_with_seats,
        &low_cash_tuning,
    );
    assert!(
        !plan_low_with_seats.infantry.is_empty(),
        "with lift_seats > 0, Barracks must still train combat drop infantry below InfantryCredits"
    );
    assert!(
        !plan_low_with_seats.infantry.contains(&2) && !plan_low_with_seats.infantry.contains(&3),
        "low-cash lift_seats training must still exclude ADOG and SNIPE"
    );
}

#[test]
fn view_sets_deploy_transitioning_for_deploying_and_undeploying_infantry() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::commander_bridge::fixtures::{DO_DEPLOY, DO_DEPLOYED};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=SA\n[SA]\nVerses=100%,100%,100%,50%,50%,50%,50%,50%,50%,50%,100%\n\
         [BULLET]\nAG=yes\n\
         [GIGun]\nDamage=25\nROF=25\nRange=4\nWarhead=SA\nProjectile=BULLET\n\
         [ParaGun]\nDamage=60\nROF=20\nRange=6\nWarhead=SA\nProjectile=BULLET\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nOwner=Americans\nPrimary=GIGun\nSecondary=ParaGun\nDeployer=yes\nDeployFire=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 96, 32);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let gi = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .unwrap();

    for (doing, expect_deployed, expect_transitioning) in [
        (0, false, false),
        (DO_DEPLOY, true, true),
        (DO_DEPLOYED, true, false),
        (31, true, true), // UNDEPLOY_DOING
    ] {
        sim.entities_mut_for_test()
            .get_mut(gi)
            .unwrap()
            .mission_leaf
            .set_infantry_doing_verified(doing)
            .unwrap();
        let v = view::View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
        let own = v.own.iter().find(|u| u.id == gi).unwrap();
        assert_eq!(
            own.deployed, expect_deployed,
            "doing={doing} deployed mismatch"
        );
        assert_eq!(
            own.deploy_transitioning, expect_transitioning,
            "doing={doing} deploy_transitioning mismatch"
        );
    }
}

#[test]
fn structure_avoidance_sees_through_shroud_and_fog_and_deduplicates_orders() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::combat::TargetKind;
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;
    use army::obstacles::GroundCellBlock;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n2=Neutral\n\
         [Sides]\nAllied=Americans\nSoviet=Russians\nCivilian=Neutral\n\
         [Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n\
         [Neutral]\nSide=Civilian\nMultiplayPassive=yes\n\
         [BuildingTypes]\n0=NABNKR\n1=NAPOWR\n\
         [NABNKR]\nStrength=600\nCost=500\nOwner=Neutral,Russians\nArmor=steel\nSight=4\n\
         [NAPOWR]\nStrength=750\nCost=800\nOwner=Russians\nArmor=wood\nSight=4\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=6\nOwner=Russians\nSight=4\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 521, 32);
    let ai = sim.intern("Russians");
    let neutral = sim.intern("Neutral");
    let mut civ = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    crate::sim::commander_bridge::fixtures::resolve_multiplay_passive(
        &mut civ,
        &rules,
        Some("Neutral"),
    );
    sim.register_house(civ);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);

    // Far neutral bunker outside the tank's sight (Sight=4).
    sim.spawn_object("NABNKR", "Neutral", 22, 18, 0, &rules)
        .unwrap();
    // Near neutral bunker inside the tank's sight.
    sim.spawn_object("NABNKR", "Neutral", 14, 18, 0, &rules)
        .unwrap();
    let tank_id = sim
        .spawn_object("MTNK", "Russians", 12, 18, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, ai, false, true).unwrap();
    for fog in [true, false] {
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = fog;
        let avoid = army::StructureAvoidance::new(&sim, &rules, &view, &profiles);
        for x in [14, 22] {
            assert_eq!(
                avoid.classify_cell(x, 18, false),
                GroundCellBlock::PassiveStructure
            );
        }
    }

    // Orders::attack_move snaps to the Euclidean-nearest cardinal cell (not a
    // diagonal corner) and stores the snapped key in ArmyState::orders so a
    // repeat think with the unit idle at the snapped cell issues NO spam.
    let mut state = army::ArmyState::default();
    let tank_own = view.own.iter().find(|u| u.id == tank_id).unwrap();
    let mut orders1 = army::Orders::new(ai, 10, 10).with_structure_avoidance(
        army::StructureAvoidance::new(&sim, &rules, &view, &profiles),
    );
    orders1.attack_move(&mut state, &[tank_own], (14, 18));
    let snapped = match &orders1.groups()[0][0].payload {
        Command::AttackMove {
            destination: Some(TargetKind::Cell(rx, ry)),
            ..
        } => (*rx, *ry),
        other => panic!("expected snapped AttackMove, got {other:?}"),
    };
    assert_eq!(
        model::distance_sq(snapped, (14, 18)),
        1,
        "cardinal neighbor (d^2=1) must beat diagonal corners (d^2=2): got {snapped:?}"
    );
    assert_eq!(
        snapped,
        (13, 18),
        "tie-break toward unit at (12, 18) picks (13, 18)"
    );

    // Next think with unit idle at `snapped`: dedupe suppresses repeat orders.
    let mut arrived = tank_own.clone();
    arrived.cell = snapped;
    let mut orders2 = army::Orders::new(ai, 25, 25).with_structure_avoidance(
        army::StructureAvoidance::new(&sim, &rules, &view, &profiles),
    );
    orders2.attack_move(&mut state, &[&arrived], (14, 18));
    assert!(
        orders2.groups().is_empty(),
        "standing idle at snapped cell must not re-issue duplicate orders: {:?}",
        orders2.groups()
    );
}

#[test]
fn snapped_attack_move_and_passive_breakout_spare_neutral_bunker() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::combat::TargetKind;
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::{FrameEffects, TickLane};

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &clear_ground_ini(
            "[Clear]\nBuildable=yes\nTrack=100%\nWheel=100%\nFoot=100%\n\
             [Countries]\n0=Americans\n1=Russians\n2=Neutral\n\
             [Sides]\nAllied=Americans\nSoviet=Russians\nCivilian=Neutral\n\
             [Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n\
             [Neutral]\nSide=Civilian\nMultiplayPassive=yes\n\
             [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Cannon]\nAG=yes\n\
             [TankGun]\nDamage=50\nROF=20\nRange=5\nWarhead=AP\nProjectile=Cannon\nSpeed=100\n\
             [BuildingTypes]\n0=NABNKR\n1=NAPOWR\n\
             [NABNKR]\nStrength=600\nCost=500\nOwner=Neutral,Russians\nArmor=steel\nSight=4\n\
             [NAPOWR]\nStrength=750\nCost=800\nOwner=Russians,Americans\nArmor=wood\nSight=4\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nCost=700\nSpeed=6\nROT=5\nSpeedType=Track\nOwner=Russians\nPrimary=TankGun\nSight=8\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n",
        ),
        &crate::rules::ini_parser::IniFile::from_str("[NABNKR]\nFoundation=2x2\n"),
    )
    .unwrap();

    let setup = |seed| {
        let mut sim = rival_arena_with_size(&rules, seed, 32);
        let ai = sim.intern("Russians");
        let neutral = sim.intern("Neutral");
        let mut civ = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
        crate::sim::commander_bridge::fixtures::resolve_multiplay_passive(
            &mut civ,
            &rules,
            Some("Neutral"),
        );
        sim.register_house(civ);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.spawn_object("NAPOWR", "Russians", 6, 6, 0, &rules)
            .expect("ai base");
        sim.spawn_object("NAPOWR", "Americans", 28, 28, 0, &rules)
            .expect("enemy base");
        let bunker = sim
            .spawn_object("NABNKR", "Neutral", 18, 18, 0, &rules)
            .expect("2x2 neutral bunker");
        let tank = sim
            .spawn_object("MTNK", "Russians", 16, 18, 0, &rules)
            .expect("ai tank");
        (sim, ai, bunker, tank)
    };

    // Negative control: an unsnapped AttackMove directly onto the 2x2 bunker's
    // cell reproduces the native Override(Attack) fire on the neutral bunker.
    {
        let (mut sim, _, bunker, tank) = setup(522);
        assert!(sim.apply_command(
            "Russians",
            &Command::AttackMove {
                entity_id: tank,
                target: None,
                destination: Some(TargetKind::Cell(18, 18)),
            },
            Some(&rules),
        ));
        let initial_hp = sim.entities().health(bunker).unwrap().current();
        let mut fired_on_bunker = false;
        for _ in 0..240 {
            let frame = sim
                .advance_app_frame(
                    &[],
                    &rules,
                    67,
                    TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .unwrap();
            if frame
                .fire_events
                .iter()
                .any(|shot| shot.target == TargetKind::Entity(bunker))
            {
                fired_on_bunker = true;
                break;
            }
        }
        let (t, t_hot) = sim.entities().get_with_hot(tank).unwrap();
        assert!(
            fired_on_bunker,
            "unsnapped AttackMove onto neutral bunker must reproduce Override(Attack) (hp={initial_hp}->{}, tank=({},{}), mission={:?}, target={:?}, nav={:?})",
            sim.entities().health(bunker).unwrap().current(),
            t.position.rx(),
            t.position.ry(),
            t_hot.mission().effective().known(),
            sim.entities().attack_target_of(tank),
            t.navigation.nav_com(),
        );
    }

    // With StructureAvoidance wired into Orders, the snapped AttackMove spares
    // the 2x2 neutral bunker completely.
    let (mut sim, ai, bunker, tank) = setup(522);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, ai, false, true).unwrap();
    let mut state = army::ArmyState::default();
    let tank_own = view.own.iter().find(|u| u.id == tank).unwrap();
    let mut orders = army::Orders::new(ai, 1, 1).with_structure_avoidance(
        army::StructureAvoidance::new(&sim, &rules, &view, &profiles),
    );
    orders.attack_move(&mut state, &[tank_own], (18, 18));
    let groups = orders.into_groups();
    assert_eq!(groups.len(), 1);
    assert!(sim.apply_command("Russians", &groups[0][0].payload, Some(&rules)));
    let initial_hp = sim.entities().health(bunker).unwrap().current();
    for _ in 0..240 {
        let frame = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert!(
            !frame
                .fire_events
                .iter()
                .any(|shot| shot.target == TargetKind::Entity(bunker)),
            "snapped AttackMove must never fire on the neutral bunker"
        );
    }
    assert_eq!(sim.entities().health(bunker).unwrap().current(), initial_hp);

    // Passive-structure breakout: if a tank is latched onto the neutral bunker
    // via Override(Attack) or an evacuated garrison, Orders::attack_move pulls
    // it off once the 30-frame breakout cooldown elapses.
    assert!(sim.apply_command(
        "Russians",
        &Command::Attack {
            attacker_id: tank,
            target_id: bunker,
        },
        Some(&rules),
    ));
    let view_stuck = view::View::read(&sim, &rules, &profiles, ai, false, true).unwrap();
    let stuck_own = view_stuck.own.iter().find(|u| u.id == tank).unwrap();
    let mut orders_break = army::Orders::new(ai, 50, 50).with_structure_avoidance(
        army::StructureAvoidance::new(&sim, &rules, &view_stuck, &profiles),
    );
    orders_break.attack_move(&mut state, &[stuck_own], (18, 18));
    assert_eq!(
        orders_break.groups().len(),
        1,
        "tank latched onto passive bunker must be redirected off it"
    );
    // Within 30 frames, repeat think does not spam commands.
    let mut orders_cooldown = army::Orders::new(ai, 60, 60).with_structure_avoidance(
        army::StructureAvoidance::new(&sim, &rules, &view_stuck, &profiles),
    );
    orders_cooldown.attack_move(&mut state, &[stuck_own], (18, 18));
    assert!(orders_cooldown.groups().is_empty());
}

#[test]
fn structure_avoidance_handles_special_buildings_water_and_halts() {
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
    use crate::sim::house_state::HouseState;
    use crate::sim::pathfinding::{LandType, PathGrid, test_support::ZoneGrid};
    use crate::sim::scenario_session::ScenarioGameMode;
    use army::obstacles::GroundCellBlock;

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n2=Neutral\n\
             [Sides]\nAllied=Americans\nSoviet=Russians\nCivilian=Neutral\n\
             [Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n\
             [Neutral]\nSide=Civilian\nMultiplayPassive=yes\n\
             [BuildingTypes]\n0=NABNKR\n1=NEGLAMP\n2=GAGATE_A\n3=NADEPT\n4=NAWEAP\n5=NADEPT_SOLID\n\
             [NABNKR]\nStrength=600\nCost=500\nOwner=Neutral\nSight=4\n\
             [NEGLAMP]\nStrength=600\nOwner=Neutral\nInvisibleInGame=yes\n\
             [GAGATE_A]\nStrength=600\nOwner=Russians\nGate=yes\n\
             [NADEPT]\nStrength=800\nOwner=Russians\nUnitRepair=yes\nNumberImpassableRows=0\n\
             [NADEPT_SOLID]\nStrength=800\nOwner=Russians\nSight=4\nUnitRepair=yes\n\
             [NAWEAP]\nStrength=1000\nOwner=Russians\nFactory=UnitType\nBib=yes\n\
             [VehicleTypes]\n0=MTNK\n1=SAPC\n2=CRUSH\n\
             [MTNK]\nStrength=300\nCost=700\nSpeed=6\nOwner=Russians\nSight=12\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
             [SAPC]\nStrength=200\nCost=900\nSpeed=8\nOwner=Russians\nSight=12\nLocomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Amphibious\n\
             [CRUSH]\nStrength=300\nCost=1000\nSpeed=6\nOwner=Russians\nSight=12\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=AmphibiousCrusher\n\
             [AircraftTypes]\n0=ORCA\n\
             [ORCA]\nStrength=150\nCost=1200\nSpeed=12\nOwner=Russians\nSight=12\nLocomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Fly\n",
        ),
        &crate::rules::ini_parser::IniFile::from_str(
            "[NAWEAP]\nFoundation=2x2\n[NADEPT]\nFoundation=2x2\n",
        ),
    )
    .unwrap();

    // 32x32 map: x < 16 is water (except a 2-cell island at (4, 4) and (5, 4)
    // for the surrounded-passive refusal check), x >= 16 is land; coastal
    // neutral bunker at (16, 16).
    let (w, h) = (32u16, 32u16);
    let mut cells = Vec::with_capacity(usize::from(w) * usize::from(h));
    for y in 0..h {
        for x in 0..w {
            let mut c = ResolvedTerrainCell::clear_for_test(x, y);
            let water = x < 16 && !((x == 4 || x == 5) && y == 4);
            c.zone_type = if water {
                zone_class::WATER
            } else {
                zone_class::GROUND
            };
            c.land_type = if water {
                LandType::Water.as_index()
            } else {
                LandType::Clear.as_index()
            };
            cells.push(c);
        }
    }
    let terrain = ResolvedTerrainGrid::from_cells(w, h, cells);
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&path_grid, &terrain, &[], w, h);
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 523, w);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    *sim.resolved_terrain_mut_for_test() = Some(terrain);
    *sim.zone_grid_mut_for_test() = Some(zones.into());
    let ai = sim.intern("Russians");
    let neutral = sim.intern("Neutral");
    let mut civ = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    crate::sim::commander_bridge::fixtures::resolve_multiplay_passive(
        &mut civ,
        &rules,
        Some("Neutral"),
    );
    sim.register_house(civ);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);

    // Coastal neutral bunker at (16, 16) and standalone InvisibleInGame lamp at (18, 16).
    sim.spawn_object("NABNKR", "Neutral", 16, 16, 0, &rules)
        .unwrap();
    sim.spawn_object("NEGLAMP", "Neutral", 18, 16, 0, &rules)
        .unwrap();
    // Own gate, service depot pad, solid depot (default NumberImpassableRows=-1),
    // and bibbed factory.
    sim.spawn_object("GAGATE_A", "Russians", 20, 16, 0, &rules)
        .unwrap();
    sim.spawn_object("NADEPT", "Russians", 22, 16, 0, &rules)
        .unwrap();
    sim.spawn_object("NADEPT_SOLID", "Russians", 25, 16, 0, &rules)
        .unwrap();
    sim.spawn_object("NAWEAP", "Russians", 22, 20, 0, &rules)
        .unwrap();
    // 2-cell island: own building on (4, 4) + neutral bunker on (5, 4) leaves
    // zero clear reachable cells in that component.
    sim.spawn_object("NADEPT_SOLID", "Russians", 4, 4, 0, &rules)
        .unwrap();
    sim.spawn_object("NABNKR", "Neutral", 5, 4, 0, &rules)
        .unwrap();
    let tank_id = sim
        .spawn_object("MTNK", "Russians", 19, 16, 0, &rules)
        .unwrap();
    let apc_id = sim
        .spawn_object("SAPC", "Russians", 14, 16, 0, &rules)
        .unwrap();
    let crusher_id = sim
        .spawn_object("CRUSH", "Russians", 14, 17, 0, &rules)
        .unwrap();
    let orca_id = sim
        .spawn_object("ORCA", "Russians", 19, 14, 0, &rules)
        .unwrap();

    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, ai, false, true).unwrap();
    let avoid = army::StructureAvoidance::new(&sim, &rules, &view, &profiles);

    // Standalone InvisibleInGame lamp at (18, 16) is clear; real neutral
    // bunker at (16, 16) classifies as PassiveStructure.
    assert_eq!(avoid.classify_cell(18, 16, false), GroundCellBlock::Clear);
    assert_eq!(
        avoid.classify_cell(16, 16, false),
        GroundCellBlock::PassiveStructure
    );
    // Own gate, Service Depot pad (`NumberImpassableRows=0`), and War Factory
    // bib exit row (x = 23) stay clear for vehicles; a `UnitRepair=yes`
    // building with default `NumberImpassableRows=-1` and the War Factory body
    // row (x = 22) block vehicles, and `Bib=yes` exit rows block infantry and
    // shared rally points.
    assert_eq!(avoid.classify_cell(20, 16, false), GroundCellBlock::Clear);
    assert_eq!(avoid.classify_cell(22, 16, false), GroundCellBlock::Clear);
    assert_eq!(
        avoid.classify_cell(25, 16, false),
        GroundCellBlock::FriendlyStructure
    );
    assert_eq!(avoid.classify_cell(23, 20, false), GroundCellBlock::Clear);
    assert_eq!(
        avoid.classify_cell(23, 20, true),
        GroundCellBlock::FriendlyStructure
    );
    assert_eq!(
        avoid.classify_cell(22, 20, false),
        GroundCellBlock::FriendlyStructure
    );

    // Amphibious and AmphibiousCrusher units heading to coastal neutral bunker
    // (16, 16) on land must snap to an adjacent LAND cell (x >= 16), never
    // back into water (x < 16).
    for unit_id in [apc_id, crusher_id] {
        let unit_own = view.own.iter().find(|u| u.id == unit_id).unwrap();
        let snapped = avoid
            .snap_cell_for_unit(unit_own, (16, 16))
            .expect("coastal land cell");
        assert!(
            snapped.0 >= 16 && snapped != (16, 16),
            "amphibious land destination must stay on land: {snapped:?}"
        );
    }

    // Rally snapping with home_reach = None stays on land and moves off
    // vehicle-only `Bib=yes` rows (infantry = true).
    let rally_snapped = avoid.snap_rally_cell((16, 16), None);
    assert!(
        rally_snapped.0 >= 16 && rally_snapped != (16, 16),
        "rally with home_reach=None must stay on land: {rally_snapped:?}"
    );
    let bib_rally = avoid.snap_rally_cell((23, 20), None);
    assert_ne!(
        bib_rally,
        (23, 20),
        "shared land rally must snap off vehicle-only factory bib row"
    );

    // A tank trapped on an island whose only reachable cells are occupied
    // buildings receives `None` rather than marching onto the passive bunker.
    let mut trapped_tank = view.own.iter().find(|u| u.id == tank_id).unwrap().clone();
    trapped_tank.cell = (4, 4);
    assert_eq!(avoid.snap_cell_for_unit(&trapped_tank, (5, 4)), None);

    // Self-halt (unit.cell == cell) is preserved even on a blocking cell.
    let mut halted_tank = view.own.iter().find(|u| u.id == tank_id).unwrap().clone();
    halted_tank.cell = (22, 20);
    assert_eq!(
        avoid.snap_cell_for_unit(&halted_tank, (22, 20)),
        Some((22, 20))
    );

    // Aircraft are untouched on passive structures.
    let orca_own = view.own.iter().find(|u| u.id == orca_id).unwrap();
    assert_eq!(avoid.snap_cell_for_unit(orca_own, (16, 16)), Some((16, 16)));
}

/// `HouseFire=` weighs each side by the `Firepower=` and `ROF=` its house
/// plays with: a Brutal Original AI plays the hardest row, whose `ROF=.8`
/// fires a quarter more often, so its force counts a quarter stronger. Only
/// the fire the engine set for the house counts; `Armor=` and `BuildTime=`
/// count for nothing.
#[test]
fn house_fire_weighs_the_enemy_by_its_difficulty_rof() {
    use crate::rules::rule_policy::RulePolicy;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseDifficulty;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Easy]\nArmor=1.2\nROF=.8\nBuildTime=.8\n\
         [Normal]\nArmor=1.0\nROF=1.0\nBuildTime=1.0\n\
         [Difficult]\nArmor=1.5\nROF=1.0\nBuildTime=1.5\n\
         [VehicleTypes]\n0=MTNK\n[Warheads]\n0=AP\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=BULLET\n\
         [BULLET]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 7);
    sim.intern_rule_type_ids(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let enemy = sim.interner().get("Americans").unwrap();
    let play = |sim: &mut Simulation, house: InternedId, difficulty| {
        let name = sim.interner().resolve(house).to_string();
        let country = rules.country_difficulty_biases(&name);
        sim.houses_mut_for_test()
            .get_mut(&house)
            .unwrap()
            .set_difficulty_from_rules_for_test(
                difficulty,
                &rules.general,
                country,
                RulePolicy::stock_multiplayer(),
                0,
                0,
            );
    };
    play(&mut sim, owner, HouseDifficulty::Normal);
    play(&mut sim, enemy, HouseDifficulty::Normal);
    assert_eq!(house_fires(&sim, owner), (100, 100));
    // The hardest row: ROF=.8 fires a quarter more often.
    play(&mut sim, enemy, HouseDifficulty::Hard);
    assert_eq!(house_fires(&sim, owner), (100, 125));
    // From the enemy's side, its own fire is the faster one.
    assert_eq!(house_fires(&sim, enemy), (125, 100));
    // The easiest row here changes only Armor= and BuildTime=: no fire.
    play(&mut sim, enemy, HouseDifficulty::Easy);
    assert_eq!(house_fires(&sim, owner), (100, 100));

    let mut profiles = model::Profiles::new(sim.interner(), &rules);
    let tank = sim.interner().get("MTNK").unwrap();
    let force = |profiles: &model::Profiles, count: usize| {
        let mut force = model::Force::default();
        for _ in 0..count {
            force.add(tank, profiles.get(tank).unwrap(), 300);
        }
        force
    };
    let (ours, theirs) = (force(&profiles, 5), force(&profiles, 4));
    let normal = model::ratio(&ours, &theirs, &profiles);
    let normal_edge = model::edge(&ours, &theirs, &profiles);
    (profiles.own_fire, profiles.enemy_fire) = (100, 125);
    let hard = model::ratio(&ours, &theirs, &profiles);
    let hard_edge = model::edge(&ours, &theirs, &profiles);
    // Five tanks against four: 25 / 16 by the square law, then a quarter off
    // for the faster enemy.
    assert!((155..=157).contains(&normal), "got {normal}");
    assert!(
        (hard - normal * 100 / 125).abs() <= 1,
        "got {hard} against {normal}"
    );
    assert!(hard_edge * 125 / 100 <= normal_edge && normal_edge - hard_edge * 125 / 100 <= 1);
    // Our own faster fire counts for us the same way.
    (profiles.own_fire, profiles.enemy_fire) = (125, 100);
    let ours_hard = model::ratio(&ours, &theirs, &profiles);
    assert!(
        (ours_hard - normal * 125 / 100).abs() <= 1,
        "got {ours_hard} against {normal}"
    );
}

/// `ExpandEarly=` arena: the Russians' VERA AI base on a 64-cell map (a
/// yard, two refineries, a war factory, four Rhinos worth 3600 and 1000
/// credits) with ore by its yard and a rich field far from it, at frame
/// 8000; and the SMCV's and the Rhino's vehicle indices.
fn early_expansion_arena() -> (RuleSet, Simulation, InternedId, i32, i32) {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nBaseUnit=SMCV\n\
         [AI]\nBuildConst=NACNST\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=NACNST\n1=NAREFN\n2=NAWEAP\n\
         [VehicleTypes]\n0=SMCV\n1=HTNK\n\
         [Warheads]\n0=AP\n\
         [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\nProduceCashAmount=10\nProduceCashDelay=200\nFactory=BuildingType\nUndeploysInto=SMCV\nTechLevel=1\n\
         [NAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [SMCV]\nStrength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\nPrerequisite=NAWEAP\nDeploysInto=NACNST\nTechLevel=1\n\
         [HTNK]\nStrength=400\nCost=900\nSpeed=6\nSight=6\nOwner=Americans,Russians\nPrimary=Cannon\nTechLevel=1\n\
         [Cannon]\nDamage=90\nROF=60\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{}",
        crate::sim::tiberium::test_support::tiberium_rules_text()
    )))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test().set_binary_frame_for_test(8_000);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.set_base_center_for_test(Some((10, 20)));
        house.economy_mut_for_test().set_credits_for_test(1_000);
    }
    for (name, x, y) in [
        ("NACNST", 10, 20),
        ("NAWEAP", 14, 26),
        ("NAREFN", 4, 14),
        ("NAREFN", 4, 26),
        ("HTNK", 16, 18),
        ("HTNK", 17, 18),
        ("HTNK", 16, 19),
        ("HTNK", 17, 19),
    ] {
        sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap();
    }
    // Plenty of ore by its yard (81 cells: no reason for the old rule to
    // expand) and a rich field 30 cells away.
    for (fx, fy, r) in [(6u16, 8u16, 4u16), (40, 44, 3)] {
        crate::sim::commander_bridge::fixtures::place_ore(
            &mut sim,
            (fy - r..=fy + r).flat_map(|y| (fx - r..=fx + r).map(move |x| (x, y))),
        );
    }
    let vehicles = rules.type_array_ids(crate::rules::object_type::ObjectCategory::Vehicle);
    let index = |name: &str| vehicles.iter().position(|id| id == name).unwrap() as i32;
    let (mcv, rhino) = (index("SMCV"), index("HTNK"));
    (rules, sim, owner, mcv, rhino)
}

/// One think of the `ExpandEarly=` arena's commander, after a raid on its
/// base at `raid_frame` if any.
fn early_expansion_think(
    rules: &RuleSet,
    sim: &Simulation,
    owner: InternedId,
    tuning: &BrainTuning,
    raid_frame: Option<u32>,
) -> CommanderState {
    let profiles = model::Profiles::new(sim.interner(), rules);
    let mut state = CommanderState::default();
    state.army.land_reach = Some(true);
    // The yard has been paying income. Later frames exercise a stalled economy.
    state.army.strategy.last_receipt = 7_990;
    if let Some(frame) = raid_frame {
        state.army.raid = 3_000;
        state.army.raid_frame = frame;
    }
    think(
        sim,
        rules,
        &profiles,
        tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    state
}

/// `ExpandEarly=`: at frame 8000, with its first refineries, a war factory,
/// an army of 3600, ore left at home and 1000 credits, it wants an MCV for
/// the far field and its war factory builds nothing else until it has one.
/// Without the key (frame, money, army and home ore gates) it builds tanks
/// and no MCV; after a raid on its base it builds tanks too.
#[test]
fn expand_early_saves_for_an_mcv_to_a_remote_field() {
    let (rules, sim, owner, mcv, rhino) = early_expansion_arena();
    let on = BrainTuning {
        expand_bases: true,
        expand_early: true,
        ..BrainTuning::default()
    };
    let state = early_expansion_think(&rules, &sim, owner, &on, None);
    assert_eq!(
        state.plan.unit,
        vec![mcv],
        "it saves for the expansion MCV and builds no tank meanwhile"
    );

    let off = BrainTuning {
        expand_early: false,
        ..on.clone()
    };
    let state = early_expansion_think(&rules, &sim, owner, &off, None);
    assert!(!state.plan.unit.contains(&mcv), "{:?}", state.plan.unit);
    assert!(state.plan.unit.contains(&rhino), "{:?}", state.plan.unit);

    // A raid on its base 600 frames ago: tanks first, no expansion.
    let state = early_expansion_think(&rules, &sim, owner, &on, Some(7_400));
    assert!(!state.plan.unit.contains(&mcv), "{:?}", state.plan.unit);
    assert!(state.plan.unit.contains(&rhino), "{:?}", state.plan.unit);

    // An MCV already in its war factory: no second one, tanks again.
    let mut sim = sim;
    let smcv = sim.interner().get("SMCV").unwrap();
    sim.production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(
            owner,
            crate::sim::production::ProductionCategory::Vehicle,
            smcv,
            1,
            3000,
        );
    let state = early_expansion_think(&rules, &sim, owner, &on, None);
    assert!(!state.plan.unit.contains(&mcv), "{:?}", state.plan.unit);
    assert!(state.plan.unit.contains(&rhino), "{:?}", state.plan.unit);
}

#[test]
fn early_expansion_keeps_affordable_units_when_income_stops() {
    let (rules, mut sim, owner, mcv, rhino) = early_expansion_arena();
    sim.session_mut_for_test().set_binary_frame_for_test(10_000);
    let tuning = BrainTuning {
        expand_early: true,
        ..BrainTuning::default()
    };
    let state = early_expansion_think(&rules, &sim, owner, &tuning, None);
    assert_eq!(state.plan.unit.first(), Some(&mcv));
    assert!(state.plan.unit.contains(&rhino));
}

#[test]
fn early_expansion_waits_after_a_smaller_follow_up_raid() {
    let (rules, mut sim, owner, mcv, rhino) = early_expansion_arena();
    let tuning = BrainTuning {
        expand_early: true,
        ..BrainTuning::default()
    };
    let raider = sim
        .spawn_object("HTNK", "Americans", 13, 22, 0, &rules)
        .unwrap();
    let mut state = early_expansion_think(&rules, &sim, owner, &tuning, Some(6_000));
    assert_eq!(
        state.army.raid_frame, 6_000,
        "keep the larger raid for the guard"
    );
    assert!(!state.plan.unit.contains(&mcv));
    assert!(state.plan.unit.contains(&rhino));
    sim.despawn_entity_for_test(raider);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    for (frame, expands) in [(9_199, false), (9_200, true)] {
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        think(
            &sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        assert_eq!(state.plan.unit.contains(&mcv), expands, "frame {frame}");
    }
}

#[test]
fn early_expansion_counts_an_mcv_waiting_behind_a_tank() {
    use crate::sim::production::ProductionCategory;
    let (rules, mut sim, owner, mcv, _) = early_expansion_arena();
    let tuning = BrainTuning {
        expand_early: true,
        ..BrainTuning::default()
    };
    let tank = sim.interner().get("HTNK").unwrap();
    let smcv = sim.interner().get("SMCV").unwrap();
    let factories = sim.production_mut_for_test().factories_mut();
    factories.test_enqueue_kernel(owner, ProductionCategory::Vehicle, tank, 1, 900);
    factories.test_enqueue_kernel(owner, ProductionCategory::Vehicle, smcv, 2, 3000);
    assert!(
        factories
            .holders_insertion_ordered()
            .any(|(_, f)| f.queue().iter().any(|e| e.type_id == smcv))
    );
    let state = early_expansion_think(&rules, &sim, owner, &tuning, None);
    assert!(!state.plan.unit.contains(&mcv));
}

#[test]
fn early_expansion_stops_at_three_yards() {
    let (rules, mut sim, owner, mcv, _) = early_expansion_arena();
    let tuning = BrainTuning {
        expand_early: true,
        ..BrainTuning::default()
    };
    for (x, expands) in [(5, true), (18, false)] {
        sim.spawn_object("NACNST", "Russians", x, 30, 0, &rules)
            .unwrap();
        let state = early_expansion_think(&rules, &sim, owner, &tuning, None);
        assert_eq!(state.plan.unit.contains(&mcv), expands);
    }
}

#[test]
fn a_small_raid_delays_expansion_without_prolonging_defense() {
    let (rules, mut sim, owner, mcv, _) = early_expansion_arena();
    let tuning = BrainTuning {
        next_gen: true,
        expand_early: true,
        ..BrainTuning::default()
    };
    sim.spawn_object("HTNK", "Americans", 13, 22, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut state = CommanderState::default();
    state.army.land_reach = Some(true);
    state.army.strategy.approach = Approach::Defend;
    state.army.strategy.since = 7_600;
    state.army.strategy.last_alarm = 7_600;
    for frame in [8_000, 8_180, 8_200] {
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        think(
            &sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        assert!(!state.plan.unit.contains(&mcv));
    }
    assert_ne!(state.army.strategy.approach, Approach::Defend);
    assert_eq!(state.army.strategy.last_alarm, 8_200);
}

#[test]
fn yard_replacement_uses_the_cost_of_the_available_vehicle() {
    use crate::rules::object_type::ObjectCategory;
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[General]\nBaseUnit=RIG\nPrerequisiteFactory=WORKS\n[AI]\nBuildConst=YARD\nBuildWeapons=WORKS\nBuildRefinery=REF\n\
         [Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=YARD\n1=WORKS\n2=REPAIR\n3=REF\n\
         [YARD]\nOwner=Russians\nStrength=700\nFactory=BuildingType\nConstructionYard=yes\nTechLevel=1\n\
         [WORKS]\nOwner=Russians\nStrength=900\nFactory=UnitType\nTechLevel=1\n\
         [REF]\nStrength=600\nOwner=Russians\nTechLevel=1\nRefinery=yes\n\
         [REPAIR]\nOwner=Russians\nStrength=500\nUnitRepair=yes\nTechLevel=1\n\
         [VehicleTypes]\n0=RIG\n1=SPARE\n\
         [RIG]\nStrength=700\nCost=3000\nSpeed=4\nTechLevel=5\nOwner=Russians\nDeploysInto=YARD\nPrerequisite=FACTORY,REPAIR\n\
         [SPARE]\nStrength=400\nCost=1750\nSpeed=5\nTechLevel=9\nOwner=Russians\nDeploysInto=YARD\nPrerequisite=FACTORY\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 5, 48);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_country_for_test(Some(owner));
    house.set_tech_level_for_test(10);
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    house.set_base_center_for_test(Some((12, 14)));
    house.economy_mut_for_test().set_credits_for_test(2300);
    sim.spawn_object("WORKS", "Russians", 10, 13, 0, &rules)
        .unwrap();
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(&sim, &rules, owner);
    assert!(roster.can_build(&sim, &rules, rules.object("SPARE").unwrap()));
    assert!(!roster.can_build(&sim, &rules, rules.object("RIG").unwrap()));
    let spare = rules
        .type_array_index(ObjectCategory::Vehicle, "SPARE")
        .unwrap();
    let state = depot_think(
        &rules,
        &sim,
        owner,
        &BrainTuning {
            next_gen: true,
            ..Default::default()
        },
    );
    assert_eq!(state.plan.unit.first(), Some(&spare));
    assert_eq!(state.plan.reserve, 1750);

    // A depot is unnecessary if another MCV is ready, and useless
    // if the tech level excludes both vehicles.
    let mut base = sim.clone();
    for (id, x, y) in [("YARD", 15, 16), ("REF", 10, 22), ("REF", 20, 22)] {
        base.spawn_object(id, "Russians", x, y, 0, &rules).unwrap();
    }
    let repair = rules.building_type_index("REPAIR").unwrap();
    let protect = BrainTuning {
        next_gen: true,
        expand_bases: false,
        mcv_prerequisites: true,
        ..Default::default()
    };
    for (level, need) in [(10, false), (1, false), (5, true)] {
        base.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_tech_level_for_test(level);
        let state = depot_think(&rules, &base, owner, &protect);
        assert_eq!(state.wanted_building == Some(repair), need, "level {level}");
    }
    // Both vehicles are now unlocked. There are no miners to make
    // the first vehicle affordable.
    sim.spawn_object("REPAIR", "Russians", 24, 16, 0, &rules)
        .unwrap();
    let plan = depot_think(&rules, &sim, owner, &protect).plan;
    assert_eq!(plan.unit.first(), Some(&spare));
    assert_eq!(plan.reserve, 1750);
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .set_credits_for_test(3000);
    let first = rules
        .type_array_index(ObjectCategory::Vehicle, "RIG")
        .unwrap();
    let plan = depot_think(&rules, &sim, owner, &protect).plan;
    assert_eq!(plan.unit.first(), Some(&first));
    assert_eq!(plan.reserve, 3000);
}

#[test]
fn expansion_defense_checks_weapon_power_and_spending_limits() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    let ini = clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [AI]\nBuildConst=HUB\nBuildRefinery=REFN\nBuildWeapons=WORKS\n\
         [BuildingTypes]\n0=HUB\n1=REFN\n2=WORKS\n3=POWER\n4=WEAK\n5=TOWER\n6=SHORT\n\
         [HUB]\nBaseNormal=yes\nConstructionYard=yes\nFactory=BuildingType\nStrength=800\nArmor=wood\nTechLevel=1\nOwner=Russians\n\
         [REFN]\nRefinery=yes\nStrength=800\nTechLevel=1\nOwner=Russians\n\
         [WORKS]\nFactory=UnitType\nStrength=900\nTechLevel=1\nOwner=Russians\n\
         [POWER]\nPower=200\nStrength=400\nOwner=Russians\nTechLevel=1\n\
         [WEAK]\nIsBaseDefense=yes\nAntiArmorValue=5\nPower=-5\nStrength=500\nCost=100\nPrimary=Blank\nOwner=Russians\nTechLevel=1\n\
         [TOWER]\nAdjacent=4\nIsBaseDefense=yes\nAntiArmorValue=5\nPower=-60\nStrength=500\nCost=1100\nPrimary=Gun\nOwner=Russians\nTechLevel=1\n\
         [SHORT]\nAdjacent=4\nIsBaseDefense=yes\nAntiArmorValue=5\nStrength=500\nCost=100\nPrimary=ShortGun\nOwner=Russians\nTechLevel=1\n[VehicleTypes]\n0=RAIDER\n[RAIDER]\nArmor=heavy\nStrength=200\nCost=700\nSpeed=6\nPrimary=RaidGun\n\
         [Warheads]\n0=AP\n1=NOARMOR\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [NOARMOR]\nVerses=100%,100%,100%,0%,0%,0%,100%,100%,100%,100%,100%\n\
         [RaidGun]\nDamage=45\nROF=30\nRange=7\nWarhead=AP\nProjectile=SHELL\n[ShortGun]\nDamage=45\nROF=30\nRange=1\nWarhead=AP\nProjectile=SHELL\n[Gun]\nDamage=45\nROF=30\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [Blank]\nDamage=45\nROF=30\nRange=5\nWarhead=NOARMOR\nProjectile=SHELL\n[SHELL]\nAG=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &crate::rules::ini_parser::IniFile::from_str(
            "[HUB]\nFoundation=3x3\n[WEAK]\nFoundation=1x1\n[TOWER]\nFoundation=1x1\n[SHORT]\nFoundation=1x1\n"
        ),
    ).unwrap();
    let mut sim = rival_arena_with_size(&rules, 17, 80);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(80, 80));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(80, 80);
    let owner = sim.interner().get("Russians").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_country_for_test(Some(owner));
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    house.set_base_center_for_test(Some((10, 20)));
    for (name, x, y) in [
        ("HUB", 10, 20),
        ("HUB", 45, 20),
        ("REFN", 8, 14),
        ("REFN", 8, 26),
        ("WORKS", 16, 20),
        ("POWER", 18, 14),
    ] {
        sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap();
    }
    // The two vehicles share a sector. The first is outside the
    // response radius, but the second is on the outpost's doorstep.
    let leader = sim
        .spawn_object("RAIDER", "Americans", 70, 4, 0, &rules)
        .unwrap();
    let near = sim
        .spawn_object("RAIDER", "Americans", 57, 20, 0, &rules)
        .unwrap();
    let tower = rules.building_type_index("TOWER").unwrap();
    let decide = |sim: &mut Simulation, money, spare, next_gen| {
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .economy_mut_for_test()
            .set_credits_for_test(money);
        let mut power = crate::sim::power_system::PowerState::default();
        power.set_total_output_for_test(spare);
        sim.power_states_mut_for_test().insert(owner, power);
        depot_think(
            &rules,
            sim,
            owner,
            &BrainTuning {
                next_gen,
                ..Default::default()
            },
        )
        .wanted_building
    };
    // A cheaper gun cannot reach the firing line from a legal site.
    assert_eq!(decide(&mut sim, 2200, 60, true), Some(tower));
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut index = view::FrameWorldIndex::default();
    index.rebuild(&sim, &rules, &profiles, true);
    let view =
        view::View::read_with_index(&sim, &rules, &profiles, owner, false, false, &index).unwrap();
    assert!(view.seen.iter().any(|e| e.id == leader));
    assert!(view.formation_members().any(|e| e.id == near));
    let mut grouped = CommanderState::default();
    grouped.army.land_reach = Some(false);
    let _ = think_with_cache(
        &sim,
        &rules,
        &profiles,
        &BrainTuning {
            next_gen: true,
            ..Default::default()
        },
        owner,
        &mut grouped,
        Dice::new(1),
        true,
        &mut HouseScratch::default(),
        &Default::default(),
        Some(&index),
        None,
    );
    assert_eq!(grouped.wanted_building, Some(tower));
    assert_eq!(
        grouped.memory.objects.get(&near).map(|e| e.cell),
        Some((57, 20))
    );
    for (money, power, next_gen) in [(2199, 60, true), (2200, 59, true), (2200, 60, false)] {
        let choice = decide(&mut sim, money, power, next_gen);
        assert_ne!(choice, Some(tower));
        assert_ne!(choice, rules.building_type_index("WEAK"));
        assert_ne!(choice, rules.building_type_index("SHORT"));
    }
    sim.spawn_object("TOWER", "Russians", 50, 20, 0, &rules)
        .unwrap();
    assert_ne!(decide(&mut sim, 2200, 60, true), Some(tower));
}

#[test]
fn a_bridge_trip_does_not_staff_a_tech_capture() {
    let sites = [(19, (12, 9))];
    assert!(covers_tech(None, &sites));
    assert!(covers_tech(Some(19), &sites));
    assert!(!covers_tech(Some(23), &sites));
}

#[test]
fn funded_opening_advances_technology_after_the_first_factory_and_income() {
    let rules = field_rules();
    let index = |name| rules.building_type_index(name);
    let want = |credits, next_gen, docks, cost, radar| {
        let rules = field_tech_rules(cost);
        let (mut sim, owner) = field_arena(&rules, &[], docks);
        if radar { sim.spawn_object("GARADR", "Russians", 16, 24, 0, &rules).unwrap(); }
        sim.session_mut_for_test().set_binary_frame_for_test(1800);
        sim.houses_mut_for_test().get_mut(&owner).unwrap()
            .economy_mut_for_test().set_credits_for_test(credits);
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let mut state = CommanderState::default();
        let tuning = BrainTuning {
            next_gen, smart_macro: true, radar_frames: 15000, lab_frames: 15000,
            ..Default::default()
        };
        think(&sim, &rules, &profiles, &tuning, owner, &mut state, Dice::new(1), true);
        state.wanted_building
    };
    let docks = [(29, 32), (20, 40)];
    assert_ne!(want(6_000, true, &docks, 4000, false), index("GARADR"));
    assert_eq!(want(20_000, true, &docks, 1000, true), index("LAB"));
    assert_eq!(want(20_000, true, &docks, 1000, false), index("GARADR"));
    assert_ne!(want(20_000, false, &docks, 1000, false), index("GARADR"));
    assert_ne!(want(2_000, true, &docks, 1000, false), index("GARADR"));
    assert_eq!(want(20_000, true, &docks[..1], 1000, false), index("GAREFN"));
}

#[test]
fn a_structure_order_from_the_commander_requests_automatic_placement() {
    use crate::sim::command::Command;
    use crate::sim::production::ProductionCategory;
    use crate::sim::world::FrameEffects;

    let rules = field_rules();
    let (mut sim, owner) = field_arena(&rules, &[], &[(29,32)]);
    let type_id = sim.interner().get("GARADR").unwrap();
    sim.apply_house_order_groups(
        vec![vec![CommandEnvelope::new(owner, sim.session().tick(), Command::QueueProduction { type_id })]],
        &rules,
        &mut FrameEffects::default(),
    );
    let order = sim.production().factories().view(owner, ProductionCategory::Building)
        .and_then(|f| f.object).expect("a paid order on the structure tab");
    assert_eq!(order.type_id, type_id);
    assert!(order.commander_order);
}

#[test]
fn a_profitable_third_field_waits_for_radar_and_lab() {
    let rules = field_tech_rules(1000);
    let (mut sim, owner) = field_arena(&rules, &[(31, 31), (20, 42)], &[(31, 35), (8, 24)]);
    sim.session_mut_for_test().set_binary_frame_for_test(3600);
    sim.houses_mut_for_test().get_mut(&owner).unwrap()
        .economy_mut_for_test().set_credits_for_test(5000);
    let tuning = BrainTuning {
        next_gen: true, smart_macro: true, radar_frames: 15000, lab_frames: 15000,
        refinery_at_ore: true, refineries_per_field: true, refinery_needs_ore: true,
        ..Default::default()
    };
    for wanted in ["GARADR", "LAB", "GAREFN"] {
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let mut state = CommanderState::default();
        think(&sim, &rules, &profiles, &tuning, owner, &mut state, Dice::new(1), true);
        assert_eq!(state.wanted_building, rules.building_type_index(wanted), "{wanted}");
        if wanted != "GAREFN" {
            sim.spawn_object(wanted, "Russians", if wanted == "LAB" {12} else {16}, 24, 0, &rules).unwrap();
        }
    }
}

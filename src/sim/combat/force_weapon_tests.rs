//! End-to-end tests for Phobos `ForceWeapon.*` / `ForceAAWeapon.*` selection.
//!
//! Phobos source: `TechnoTypeExt::SelectForceWeapon` (`Body.cpp:66-156`),
//! `ApplyForceWeaponInRange` (`WeaponHelpers.cpp:302-360`) and the
//! `0x6F3428` hook (`Hooks.Firing.cpp`).

use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::{attacker_facts, select_weapon_against};
use crate::sim::world::{Simulation, intern_rule_type_ids};

fn force_rules(extra_global: &str) -> RuleSet {
    let rules_ini = format!(
        "[General]\nName=Test\n{extra_global}\
         [Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=INF\n\
         [VehicleTypes]\n0=FORCE\n1=TANK\n2=SUB\n3=SINGLE\n\
         [BuildingTypes]\n0=BLD\n1=DEF\n\
         [AircraftTypes]\n0=JET\n\
         [Projectiles]\n0=P\n\
         [P]\nInviso=yes\nAG=yes\nAA=yes\n\
         [Warheads]\n0=WH\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WeaponTypes]\n0=W0\n1=W1\n2=W2\n3=W3\n\
         [W0]\nDamage=10\nRange=4\nROF=20\nSpeed=100\nProjectile=P\nWarhead=WH\n\
         [W1]\nDamage=10\nRange=2\nROF=20\nSpeed=100\nProjectile=P\nWarhead=WH\n\
         [W2]\nDamage=10\nRange=6\nROF=20\nSpeed=100\nProjectile=P\nWarhead=WH\n\
         [W3]\nDamage=10\nRange=1\nROF=20\nSpeed=100\nProjectile=P\nWarhead=WH\n\
         [FORCE]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nSight=9\n\
         TurretCount=0\nMultiWeapon=yes\nWeaponCount=4\nMultiWeapon.SelectCount=4\n\
         Weapon1=W0\nWeapon2=W1\nWeapon3=W2\nWeapon4=W3\n\
         [SINGLE]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nSight=9\n\
         Primary=W0\nSecondary=W1\n\
         [TANK]\nOwner=Russians\nStrength=500\nArmor=heavy\nSpeed=6\nSight=6\n\
         [SUB]\nOwner=Russians\nStrength=500\nArmor=heavy\nSpeed=6\nSight=6\n\
         Naval=yes\nCloakable=yes\n\
         [INF]\nOwner=Russians\nStrength=125\nArmor=none\nSpeed=4\nSight=5\n\
         [JET]\nOwner=Russians\nStrength=200\nArmor=light\nSpeed=12\nSight=8\n\
         [BLD]\nOwner=Russians\nCost=100\nPower=0\nStrength=500\nArmor=heavy\n\
         Foundation=1x1\nSight=6\nTechLevel=1\nBuildCat=Tech\n\
         [DEF]\nOwner=Russians\nCost=100\nPower=0\nStrength=500\nArmor=heavy\n\
         Foundation=1x1\nSight=6\nTechLevel=1\nBuildCat=Combat\n"
    );
    let mut rules =
        RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&rules_ini)).expect("rules");
    rules.set_phobos_for_test(true);
    rules
}

fn spawn_arena(rules: &RuleSet, attacker_type: &str) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x464f);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let attacker = sim
        .spawn_object(attacker_type, "Americans", 20, 20, 0, rules)
        .expect("attacker");
    (sim, attacker)
}

fn pick(sim: &Simulation, rules: &RuleSet, attacker: u64, target: TargetKind) -> i32 {
    let entity = sim.entities().get(attacker).unwrap();
    let mission = sim.entities().mission(attacker).unwrap();
    let obj = rules
        .object(sim.interner.resolve(entity.type_ref()))
        .unwrap();
    let facts = attacker_facts(entity, mission, obj);
    let (slot, _) = select_weapon_against(
        rules,
        entity,
        obj,
        &facts,
        Some(&target),
        sim.entities(),
        &sim.terrain_objects,
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        Some(&sim.house_alliances),
    )
    .expect("weapon selected");
    slot
}

fn cloak_runtime() -> Box<CloakRuntime> {
    Box::new(CloakRuntime::new(0))
}

#[test]
fn force_weapon_state_fields_win_in_phobos_order() {
    let mut rules = force_rules("");
    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.naval_decloaked = 1;
        fw.cloaked = 2;
        fw.disguised = 3;
        fw.under_emp = 1;
    }
    let (mut sim, attacker) = spawn_arena(&rules, "FORCE");
    let sub = sim
        .spawn_object("SUB", "Russians", 22, 20, 0, &rules)
        .unwrap();
    let inf = sim
        .spawn_object("INF", "Russians", 23, 20, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("TANK", "Russians", 24, 20, 0, &rules)
        .unwrap();
    let cloaking = sim
        .spawn_object("TANK", "Russians", 25, 20, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(sub)
        .unwrap()
        .set_cloak_for_test(Some(cloak_runtime()));
    sim.substrate
        .entities
        .get_mut(sub)
        .unwrap()
        .disguise_mut_for_test()
        .acquire(0, None, None);
    sim.substrate
        .entities
        .get_mut(inf)
        .unwrap()
        .disguise_mut_for_test()
        .acquire(0, None, None);
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .set_emp_remaining_for_test(5);
    sim.substrate
        .entities
        .get_mut(cloaking)
        .unwrap()
        .set_cloak_for_test(Some(cloak_runtime()));
    sim.substrate
        .entities
        .get_mut(cloaking)
        .unwrap()
        .cloak_mut_for_test()
        .unwrap()
        .set_state_for_test(1);

    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(sub)),
        1,
        "uncloaked disguised naval unit uses Naval.Decloaked before Disguised"
    );
    sim.substrate
        .entities
        .get_mut(sub)
        .unwrap()
        .cloak_mut_for_test()
        .unwrap()
        .set_state_for_test(2);
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(sub)),
        2,
        "cloaked disguised naval unit uses Cloaked before Disguised"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(inf)),
        3,
        "disguised infantry uses Disguised"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(tank)),
        1,
        "EMP tank uses UnderEMP"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(cloaking)),
        0,
        "cloaking (state 1) is not yet Cloaked and falls back to normal selection slot 0"
    );
}

#[test]
fn force_weapon_category_overrides_follow_target_kind_and_air_state() {
    let mut rules = force_rules("");
    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.buildings = 1;
        fw.defenses = 2;
        fw.infantry = 3;
        fw.naval_units = 1;
        fw.units = 2;
        fw.aircraft = 3;
        fw.aa_infantry = 0;
        fw.aa_units = 1;
        fw.aa_aircraft = 2;
    }
    let (mut sim, attacker) = spawn_arena(&rules, "FORCE");
    let def = sim
        .spawn_object("DEF", "Russians", 30, 20, 0, &rules)
        .unwrap();
    let bld = sim
        .spawn_object("BLD", "Russians", 33, 20, 0, &rules)
        .unwrap();
    let inf = sim
        .spawn_object("INF", "Russians", 24, 20, 0, &rules)
        .unwrap();
    let air_inf = sim
        .spawn_object("INF", "Russians", 24, 22, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("TANK", "Russians", 25, 20, 0, &rules)
        .unwrap();
    let air_tank = sim
        .spawn_object("TANK", "Russians", 25, 22, 0, &rules)
        .unwrap();
    let sub = sim
        .spawn_object("SUB", "Russians", 26, 20, 0, &rules)
        .unwrap();
    let jet = sim
        .spawn_object("JET", "Russians", 27, 22, 0, &rules)
        .unwrap();
    let air_jet = sim
        .spawn_object("JET", "Russians", 28, 22, 0, &rules)
        .unwrap();
    for id in [air_inf, air_tank, air_jet] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .put_z(500);
    }

    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(def)),
        2,
        "BuildCat=Combat building uses Defenses before Buildings"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(bld)),
        1,
        "non-defense building uses Buildings"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(inf)),
        3,
        "ground infantry uses Infantry"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(air_inf)),
        0,
        "airborne infantry uses AA.Infantry before Infantry"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(tank)),
        2,
        "ground vehicle uses Units"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(air_tank)),
        1,
        "airborne vehicle uses AA.Units before Units"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(sub)),
        1,
        "uncloaked naval unit uses Naval.Units before Units"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(jet)),
        3,
        "aircraft on the ground uses Aircraft"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(air_jet)),
        2,
        "airborne aircraft uses AA.Aircraft before Aircraft"
    );
}

#[test]
fn force_weapon_in_range_lists_order_overrides_gate_techno_only_and_aa() {
    let mut rules = force_rules("");
    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.in_range = vec![3, 2];
    }
    let (mut sim, attacker) = spawn_arena(&rules, "FORCE");
    let near = sim
        .spawn_object("TANK", "Russians", 21, 20, 0, &rules)
        .unwrap();
    let mid = sim
        .spawn_object("TANK", "Russians", 22, 20, 0, &rules)
        .unwrap();
    let far = sim
        .spawn_object("TANK", "Russians", 28, 20, 0, &rules)
        .unwrap();
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(near)),
        3,
        "first matching InRange entry wins (W3 range 1 cell at 1 cell)"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(mid)),
        2,
        "first entry out of range continues to W2 (range 6 cells)"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(far)),
        0,
        "all entries out of range falls back to normal selection slot 0"
    );

    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.in_range_overrides = vec![3.0, 0.0];
        fw.in_range_apply_range_modifiers = Some(false);
    }
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(mid)),
        3,
        "positive Overrides replaces W3's own 1-cell range with 3 cells"
    );

    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.in_range = vec![-1, 3];
        fw.in_range_overrides = vec![0.0, 10.0];
    }
    let far_five = sim
        .spawn_object("TANK", "Russians", 25, 21, 0, &rules)
        .unwrap();
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(mid)),
        0,
        "negative gate within default weapon range restores ordinary selection"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(far_five)),
        3,
        "negative gate beyond default range falls through to next forced entry"
    );

    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.in_range = vec![2];
        fw.in_range_overrides.clear();
        fw.in_range_techno_only = Some(true);
    }
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Cell(22, 20)),
        0,
        "default TechnoOnly=true skips force entries for a cell target"
    );
    rules
        .object_mut_for_test("FORCE")
        .unwrap()
        .force_weapon
        .in_range_techno_only = Some(false);
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Cell(22, 20)),
        2,
        "TechnoOnly=false applies the InRange list to cells"
    );
    rules
        .object_mut_for_test("FORCE")
        .unwrap()
        .force_weapon
        .in_range_techno_only = None;

    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.in_range = vec![3];
        fw.in_range_overrides.clear();
        fw.aa_in_range = vec![2];
        fw.aa_in_range_overrides.clear();
    }
    let jet = sim
        .spawn_object("JET", "Russians", 22, 21, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(jet)
        .unwrap()
        .position
        .put_z(500);
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(mid)),
        0,
        "ground InRange list does not use AA settings and falls back when W3 is out of range"
    );
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(jet)),
        2,
        "airborne target uses ForceAAWeapon.InRange (W2 range 6 cells at 2 cells)"
    );
    rules
        .object_mut_for_test("FORCE")
        .unwrap()
        .force_weapon
        .aa_in_range
        .clear();
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(jet)),
        0,
        "without ForceAAWeapon.InRange the ground list applies to air too and misses W3"
    );
}

#[test]
fn force_weapon_apply_range_modifiers_uses_attach_effect_range() {
    let rules_ini = "[General]\nName=Test\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FORCE\n1=TANK\n\
         [Projectiles]\n0=P\n[P]\nInviso=yes\nAG=yes\nAA=yes\n\
         [Warheads]\n0=WH\n[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WeaponTypes]\n0=W0\n1=W1\n[W0]\nDamage=10\nRange=4\nROF=20\nSpeed=100\nProjectile=P\nWarhead=WH\n\
         [W1]\nDamage=10\nRange=1\nROF=20\nSpeed=100\nProjectile=P\nWarhead=WH\n\
         [AttachEffectTypes]\n0=LONG\n[LONG]\nDuration=-1\nWeaponRange.Multiplier=2\n\
         [FORCE]\nOwner=Americans\nStrength=500\nArmor=heavy\nSpeed=6\nSight=9\n\
         MultiWeapon=yes\nWeaponCount=2\nMultiWeapon.SelectCount=2\nWeapon1=W0\nWeapon2=W1\n\
         ForceWeapon.InRange=1\nAttachEffect.AttachTypes=LONG\nAttachEffect.Delays=-1\n\
         [TANK]\nOwner=Russians\nStrength=500\nArmor=heavy\nSpeed=6\nSight=6\n";
    let mut rules =
        RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(rules_ini)).expect("rules");
    rules.set_phobos_for_test(true);
    let (mut sim, attacker) = spawn_arena(&rules, "FORCE");
    sim.update_phobos_attach_effects(attacker, &rules);
    let mid = sim
        .spawn_object("TANK", "Russians", 22, 20, 0, &rules)
        .unwrap();
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(mid)),
        0,
        "ApplyRangeModifiers defaults off, so W1 stays at 1 cell and misses 2 cells"
    );
    rules
        .object_mut_for_test("FORCE")
        .unwrap()
        .force_weapon
        .in_range_apply_range_modifiers = Some(true);
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(mid)),
        1,
        "ApplyRangeModifiers=yes folds WeaponRange.Multiplier into the forced range"
    );
}

#[test]
fn force_weapon_in_range_uses_planar_distance_and_building_foundation() {
    let mut rules = force_rules("");
    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.in_range = vec![1];
    }
    rules.object_mut_for_test("BLD").unwrap().foundation = "2x2".into();
    let (mut sim, attacker) = spawn_arena(&rules, "FORCE");
    let jet = sim
        .spawn_object("JET", "Russians", 22, 20, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(jet)
        .unwrap()
        .position
        .put_z(500);
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(jet)),
        1,
        "in-range distance is planar: a high-flying target 2 cells away matches W1's 2-cell range"
    );

    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.in_range = vec![3];
    }
    let (mut sim, attacker) = spawn_arena(&rules, "FORCE");
    let building = sim
        .spawn_object("BLD", "Russians", 21, 20, 0, &rules)
        .unwrap();
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(building)),
        3,
        "2x2 building foundation subtracts its 256-lepton discount from raw 384, inside W3's 256 range"
    );
}

#[test]
fn force_weapon_obeys_phobos_switch_and_missing_slot_falls_back() {
    let mut rules = force_rules("");
    {
        let fw = &mut rules.object_mut_for_test("FORCE").unwrap().force_weapon;
        fw.units = 2;
    }
    let (mut sim, attacker) = spawn_arena(&rules, "FORCE");
    let tank = sim
        .spawn_object("TANK", "Russians", 22, 20, 0, &rules)
        .unwrap();
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(tank)),
        2,
        "Phobos on forces slot 2 on the MultiWeapon path"
    );

    let mut switched_off = rules.clone();
    switched_off.set_phobos_for_test(false);
    assert_eq!(
        pick(&sim, &switched_off, attacker, TargetKind::Entity(tank)),
        0,
        "Phobos off ignores ForceWeapon and uses ordinary MultiWeapon selection"
    );

    rules
        .object_mut_for_test("FORCE")
        .unwrap()
        .force_weapon
        .units = 9;
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(tank)),
        0,
        "missing weapon slot is skipped and falls back instead of panicking"
    );
}

#[test]
fn force_weapon_runs_before_multi_weapon_select_count_cutoff() {
    let mut rules = force_rules("");
    rules
        .object_mut_for_test("FORCE")
        .unwrap()
        .force_weapon
        .units = 2;
    let (mut sim, attacker) = spawn_arena(&rules, "FORCE");
    let tank = sim
        .spawn_object("TANK", "Russians", 22, 20, 0, &rules)
        .unwrap();
    rules.weapon_mut_for_test("W1").unwrap().never_use = true;
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(tank)),
        0,
        "native secondary NeverUse arm runs before the ForceWeapon hook"
    );
    rules.weapon_mut_for_test("W1").unwrap().never_use = false;
    rules
        .object_mut_for_test("FORCE")
        .unwrap()
        .multi_weapon_select_count = 0;
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(tank)),
        2,
        "ForceWeapon runs before MultiWeapon's SelectCount=0 fallback"
    );
}

#[test]
fn force_weapon_works_on_single_weapon_unit_path() {
    let mut rules = force_rules("");
    {
        let fw = &mut rules.object_mut_for_test("SINGLE").unwrap().force_weapon;
        fw.units = 1;
    }
    let (mut sim, attacker) = spawn_arena(&rules, "SINGLE");
    let tank = sim
        .spawn_object("TANK", "Russians", 22, 20, 0, &rules)
        .unwrap();
    assert_eq!(
        pick(&sim, &rules, attacker, TargetKind::Entity(tank)),
        1,
        "single-weapon unit forces Secondary slot 1"
    );
    let mut off = rules.clone();
    off.set_phobos_for_test(false);
    assert_eq!(
        pick(&sim, &off, attacker, TargetKind::Entity(tank)),
        0,
        "Phobos off keeps ordinary Primary selection"
    );
}

//! End-to-end tests for Phobos `MultiWeapon` selection, `MultiWeapon.SelectCount`,
//! `MultiWeapon.IsSecondary`, multi-weapon guard range, and `Burst.FLH` fire
//! coordinates.

use crate::rules::flh::Flh;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::{attacker_facts, select_weapon_against};
use crate::sim::combat::fire_coord::{FireSource, fire_coordinate};
use crate::sim::combat::threat_range::turret_guard_weapon_range;
use crate::sim::world::{Simulation, intern_rule_type_ids};

fn multi_weapon_rules(select_count: i32, extra_mw: &str) -> RuleSet {
    let rules_ini = format!(
        "[General]\nName=Test\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=INF\n\
         [VehicleTypes]\n0=MW\n1=TANK\n\
         [AircraftTypes]\n0=JET\n\
         [Projectiles]\n0=GROUNDP\n1=AIRP\n\
         [GROUNDP]\nInviso=yes\nAG=yes\nAA=no\n\
         [AIRP]\nInviso=yes\nAG=no\nAA=yes\n\
         [Warheads]\n0=ATWH\n1=AIWH\n2=AAWH\n\
         [ATWH]\nVerses=0%,0%,0%,100%,100%,100%,100%,100%,100%,0%,0%\n\
         [AIWH]\nVerses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [AAWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WeaponTypes]\n0=ATGUN\n1=AIGUN\n2=AAGUN\n\
         [ATGUN]\nDamage=50\nRange=5\nROF=20\nSpeed=100\nBurst=2\nProjectile=GROUNDP\nWarhead=ATWH\n\
         [AIGUN]\nDamage=20\nRange=6\nROF=15\nSpeed=100\nProjectile=GROUNDP\nWarhead=AIWH\n\
         [AAGUN]\nDamage=30\nRange=9\nROF=15\nSpeed=100\nProjectile=AIRP\nWarhead=AAWH\n\
         [MW]\nOwner=Americans\nImage=MWART\nStrength=500\nArmor=heavy\nSpeed=6\nSight=9\n\
         TurretCount=0\nMultiWeapon=yes\nWeaponCount=3\n\
         MultiWeapon.SelectCount={select_count}\nMultiWeapon.IsSecondary=1\n\
         Weapon1=ATGUN\nWeapon2=AIGUN\nWeapon3=AAGUN\n{extra_mw}\
         [TANK]\nOwner=Russians\nStrength=500\nArmor=heavy\nSpeed=6\nSight=6\n\
         [INF]\nOwner=Russians\nStrength=125\nArmor=none\nSpeed=4\nSight=5\n\
         [JET]\nOwner=Russians\nStrength=200\nArmor=light\nSpeed=12\nSight=8\n"
    );
    let art_ini = IniFile::from_str(
        "[MWART]\n\
         Weapon1FLH=100,40,20\n\
         Weapon1FLH.Burst0=100,40,20\n\
         Weapon1FLH.Burst1=100,40,20\n\
         Weapon2FLH=80,50,15\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&rules_ini),
        &art_ini,
    )
    .expect("rules");
    rules.set_phobos_for_test(true);
    rules
}

fn spawn_arena(rules: &RuleSet) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x3570);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let mw = sim
        .spawn_object("MW", "Americans", 20, 20, 0, rules)
        .expect("MW");
    (sim, mw)
}

#[test]
fn multi_weapon_selects_across_three_slots_respecting_aa_verses_select_count_and_is_secondary() {
    let rules = multi_weapon_rules(3, "");
    let (mut sim, mw) = spawn_arena(&rules);
    let tank = sim
        .spawn_object("TANK", "Russians", 22, 20, 0, &rules)
        .expect("TANK");
    let inf = sim
        .spawn_object("INF", "Russians", 22, 21, 0, &rules)
        .expect("INF");
    let jet = sim
        .spawn_object("JET", "Russians", 22, 22, 0, &rules)
        .expect("JET");
    sim.substrate
        .entities
        .get_mut(jet)
        .unwrap()
        .position
        .put_z(500);

    let pick = |sim: &Simulation, rules: &RuleSet, target: TargetKind| -> i32 {
        let entity = sim.entities().get(mw).unwrap();
        let mission = sim.entities().mission(mw).unwrap();
        let obj = rules.object("MW").unwrap();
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
    };

    assert_eq!(
        pick(&sim, &rules, TargetKind::Entity(tank)),
        0,
        "heavy armor tank picks slot 0 (ATGUN)"
    );
    assert_eq!(
        pick(&sim, &rules, TargetKind::Entity(inf)),
        1,
        "none armor infantry picks slot 1 (AIGUN)"
    );
    assert_eq!(
        pick(&sim, &rules, TargetKind::Entity(jet)),
        2,
        "high-flying jet picks slot 2 (AAGUN)"
    );

    // With LandTargeting=2 over a land cell, selection is restricted to
    // MultiWeapon.IsSecondary=1 (slot 1, AIGUN with AG=yes).
    let rules_land = multi_weapon_rules(3, "LandTargeting=2\n");
    let (sim_land, mw_land) = spawn_arena(&rules_land);
    let entity_land = sim_land.entities().get(mw_land).unwrap();
    let mission_land = sim_land.entities().mission(mw_land).unwrap();
    let obj_land = rules_land.object("MW").unwrap();
    let (slot_land, _) = select_weapon_against(
        &rules_land,
        entity_land,
        obj_land,
        &attacker_facts(entity_land, mission_land, obj_land),
        Some(&TargetKind::Cell(22, 20)),
        sim_land.entities(),
        &sim_land.terrain_objects,
        sim_land.map.overlay_grid.as_ref(),
        sim_land.session.binary_frame(),
        &sim_land.interner,
        None,
        Some(&sim_land.house_alliances),
    )
    .expect("LandTargeting=2 weapon");
    assert_eq!(
        slot_land, 1,
        "LandTargeting=2 over land cell selects MultiWeapon.IsSecondary slot 1"
    );

    // With MultiWeapon.SelectCount=2, slot 2 is outside selection and jet falls back to slot 0.
    let rules2 = multi_weapon_rules(2, "");
    let (mut sim2, mw2) = spawn_arena(&rules2);
    let jet2 = sim2
        .spawn_object("JET", "Russians", 22, 22, 0, &rules2)
        .expect("JET");
    sim2.substrate
        .entities
        .get_mut(jet2)
        .unwrap()
        .position
        .put_z(500);
    let entity2 = sim2.entities().get(mw2).unwrap();
    let mission2 = sim2.entities().mission(mw2).unwrap();
    let obj2 = rules2.object("MW").unwrap();
    let (slot2, _) = select_weapon_against(
        &rules2,
        entity2,
        obj2,
        &attacker_facts(entity2, mission2, obj2),
        Some(&TargetKind::Entity(jet2)),
        sim2.entities(),
        &sim2.terrain_objects,
        sim2.map.overlay_grid.as_ref(),
        sim2.session.binary_frame(),
        &sim2.interner,
        sim2.map.resolved_terrain.as_ref(),
        Some(&sim2.house_alliances),
    )
    .expect("fallback weapon");
    assert_eq!(
        slot2, 0,
        "SelectCount=2 excludes slot 2 so airborne target falls back to slot 0"
    );
}

#[test]
fn guard_admits_aircraft_when_any_multi_weapon_slot_can_target_air() {
    use super::combat_weapon::{get_weapon, passive_scan_class_bits};
    // Phobos `TechnoTypeExt::UpdateAdditionalAttributes` (`Body.cpp:478-482`)
    // ORs `AllowedThreats` over `0..WeaponCount`, not `MultiWeapon.SelectCount`.
    for select_count in [2, 3] {
        let rules = multi_weapon_rules(select_count, "");
        let (sim, mw) = spawn_arena(&rules);
        let entity = sim.entities().get(mw).unwrap();
        let obj = rules.object("MW").unwrap();
        let facts = attacker_facts(entity, sim.entities().mission(mw).unwrap(), obj);
        let mask = passive_scan_class_bits(&rules, obj, facts, |slot| {
            get_weapon(entity, obj, slot, sim.entities(), &rules, &sim.interner)
        });
        assert!(
            mask & 4 != 0,
            "SelectCount={select_count}: Weapon3's AA threat stays in the type mask"
        );
    }
}

#[test]
fn multi_weapon_guard_range_takes_max_across_select_count_slots() {
    let rules3 = multi_weapon_rules(3, "");
    let (sim3, mw3) = spawn_arena(&rules3);
    let range3 = turret_guard_weapon_range(
        sim3.entities().get(mw3).unwrap(),
        rules3.object("MW").unwrap(),
        sim3.entities(),
        &rules3,
        &sim3.interner,
    );
    // Slot 2 (AAGUN) has Range=9 -> 9 * 256 = 2304 leptons.
    assert_eq!(range3, 9 * 256);

    let rules2 = multi_weapon_rules(2, "");
    let (sim2, mw2) = spawn_arena(&rules2);
    let range2 = turret_guard_weapon_range(
        sim2.entities().get(mw2).unwrap(),
        rules2.object("MW").unwrap(),
        sim2.entities(),
        &rules2,
        &sim2.interner,
    );
    // Only slots 0 (Range=5) and 1 (Range=6) are inside SelectCount=2 -> 6 * 256 = 1536 leptons.
    assert_eq!(range2, 6 * 256);
}

#[test]
fn burst_flh_overrides_fire_coordinate_without_lateral_mirroring() {
    let rules = multi_weapon_rules(3, "");
    let (sim, mw) = spawn_arena(&rules);
    let entity = sim.entities().get(mw).unwrap();
    let core = sim.entities().core_of(mw).unwrap();
    let obj = rules.object("MW").unwrap();
    let source = FireSource::of_entity(entity, core.body_facing(), None);

    // Weapon1 (slot 0) has explicit Weapon1FLH.Burst0 and Weapon1FLH.Burst1 both
    // at (100, 40, 20): neither should be laterally mirrored on odd burst index 1.
    let burst0 = fire_coordinate(
        sim.entities(),
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        &source,
        obj,
        0,
        0,
        Flh::default(),
    )
    .coord;
    let burst1 = fire_coordinate(
        sim.entities(),
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        &source,
        obj,
        0,
        1,
        Flh::default(),
    )
    .coord;
    assert_eq!(
        burst0, burst1,
        "explicit Weapon1FLH.Burst0/Burst1 must not be laterally mirrored by burst parity"
    );

    // Weapon2 (slot 1) has NO .BurstN overrides, only Weapon2FLH=80,50,15:
    // burst 0 and burst 1 MUST mirror laterally under Phobos.
    let w2_b0 = fire_coordinate(
        sim.entities(),
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        &source,
        obj,
        1,
        0,
        Flh::default(),
    )
    .coord;
    let w2_b1 = fire_coordinate(
        sim.entities(),
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        &source,
        obj,
        1,
        1,
        Flh::default(),
    )
    .coord;
    assert_ne!(
        w2_b0, w2_b1,
        "weapon without Burst.FLH overrides must still mirror lateral offset on odd burst"
    );
}

#[test]
fn infantry_prone_and_deployed_flh_and_burst_flh_override_fire_coordinate() {
    let rules_ini = "[General]\nName=Test\n\
         [Countries]\n0=Americans\n\
         [InfantryTypes]\n0=GI\n\
         [Projectiles]\n0=P1\n\
         [P1]\nInviso=yes\n\
         [Warheads]\n0=WH1\n\
         [WH1]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WeaponTypes]\n0=W1\n1=W2\n\
         [W1]\nDamage=15\nRange=5\nROF=20\nSpeed=100\nBurst=2\nProjectile=P1\nWarhead=WH1\n\
         [W2]\nDamage=25\nRange=6\nROF=15\nSpeed=100\nBurst=2\nProjectile=P1\nWarhead=WH1\n\
         [GI]\nOwner=Americans\nImage=GIART\nStrength=125\nArmor=none\nSpeed=4\nSight=5\n\
         Deployer=yes\nPrimary=W1\nSecondary=W2\n";
    let art_ini = IniFile::from_str(
        "[GIART]\n\
         PrimaryFireFLH=100,40,80\n\
         SecondaryFireFLH=100,40,80\n\
         PronePrimaryFireFLH=100,40,20\n\
         DeployedPrimaryFireFLH=100,40,140\n\
         DeployedSecondaryFireFLH.Burst0=100,40,200\n\
         DeployedSecondaryFireFLH.Burst1=100,40,200\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(rules_ini),
        &art_ini,
    )
    .expect("rules");
    assert!(rules.phobos(), "infantry FLH keys must enable Phobos");

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x3568);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let gi = sim
        .spawn_object("GI", "Americans", 20, 20, 0, &rules)
        .expect("GI");
    let obj = rules.object("GI").unwrap();

    let eval = |sim: &Simulation, weapon_index: i32, burst_index: i32| {
        let entity = sim.entities().get(gi).unwrap();
        let core = sim.entities().core_of(gi).unwrap();
        let source = FireSource::of_entity(entity, core.body_facing(), None);
        fire_coordinate(
            sim.entities(),
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &rules,
            &source,
            obj,
            weapon_index,
            burst_index,
            Flh::default(),
        )
        .coord
    };

    // Standing uses PrimaryFireFLH (height 80).
    let standing = eval(&sim, 0, 0);

    // Prone uses PronePrimaryFireFLH (height 20, lower than standing) and still mirrors lateral on odd burst.
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .infantry
        .as_mut()
        .unwrap()
        .set_is_prone_for_test(true);
    let prone_b0 = eval(&sim, 0, 0);
    let prone_b1 = eval(&sim, 0, 1);
    assert!(
        prone_b0.z < standing.z,
        "PronePrimaryFireFLH must lower firing height (prone={}, standing={})",
        prone_b0.z,
        standing.z
    );
    assert_ne!(
        prone_b0, prone_b1,
        "simple PronePrimaryFireFLH must still mirror lateral offset on odd burst"
    );

    // Deployed takes precedence over prone: Primary uses DeployedPrimaryFireFLH (height 140).
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .mission_leaf
        .set_infantry_doing_verified(28)
        .unwrap();
    let deployed_primary = eval(&sim, 0, 0);
    assert!(
        deployed_primary.z > standing.z,
        "DeployedPrimaryFireFLH must override standing/prone height (deployed={}, standing={})",
        deployed_primary.z,
        standing.z
    );

    // Deployed Secondary has explicit DeployedSecondaryFireFLH.Burst0/Burst1 at (100,40,200):
    // must use height 200 and NOT mirror laterally on odd burst.
    let deployed_sec_b0 = eval(&sim, 1, 0);
    let deployed_sec_b1 = eval(&sim, 1, 1);
    assert!(
        deployed_sec_b0.z > deployed_primary.z,
        "DeployedSecondaryFireFLH.Burst0 must override simple FLH height (burst={}, simple={})",
        deployed_sec_b0.z,
        deployed_primary.z
    );
    assert_eq!(
        deployed_sec_b0, deployed_sec_b1,
        "explicit DeployedSecondaryFireFLH.Burst0/Burst1 must not laterally mirror"
    );
}

#[test]
fn prone_and_deployed_infantry_without_posture_keys_skip_standing_burst_flh() {
    let rules_ini = "[General]\nName=Test\n\
         [Countries]\n0=Americans\n\
         [InfantryTypes]\n0=GI\n\
         [Projectiles]\n0=P1\n\
         [P1]\nInviso=yes\n\
         [Warheads]\n0=WH1\n\
         [WH1]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WeaponTypes]\n0=W1\n\
         [W1]\nDamage=15\nRange=5\nROF=20\nSpeed=100\nBurst=2\nProjectile=P1\nWarhead=WH1\n\
         [GI]\nOwner=Americans\nImage=GIART\nStrength=125\nArmor=none\nSpeed=4\nSight=5\n\
         Deployer=yes\nPrimary=W1\n";
    let art_ini = IniFile::from_str(
        "[GIART]\n\
         PrimaryFireFLH=100,40,80\n\
         PrimaryFireFLH.Burst0=100,40,500\n\
         PrimaryFireFLH.Burst1=100,40,500\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(rules_ini),
        &art_ini,
    )
    .expect("rules");
    assert!(rules.phobos(), "standing Burst.FLH keys must enable Phobos");

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x3568);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let gi = sim
        .spawn_object("GI", "Americans", 20, 20, 0, &rules)
        .expect("GI");
    let obj = rules.object("GI").unwrap();
    assert!(obj.infantry_phobos_flh().is_none());

    let eval = |sim: &Simulation, burst_index: i32| {
        let entity = sim.entities().get(gi).unwrap();
        let core = sim.entities().core_of(gi).unwrap();
        let source = FireSource::of_entity(entity, core.body_facing(), None);
        fire_coordinate(
            sim.entities(),
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &rules,
            &source,
            obj,
            0,
            burst_index,
            Flh::default(),
        )
        .coord
    };

    let standing = eval(&sim, 0);
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .infantry
        .as_mut()
        .unwrap()
        .set_is_prone_for_test(true);
    let prone_b0 = eval(&sim, 0);
    let prone_b1 = eval(&sim, 1);
    assert_eq!(
        standing.z - prone_b0.z,
        420,
        "prone infantry without posture keys must use the weapon FLH, not standing Burst0"
    );
    assert_ne!(
        prone_b0, prone_b1,
        "fallback weapon FLH still mirrors lateral offset on odd burst"
    );

    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .mission_leaf
        .set_infantry_doing_verified(28)
        .unwrap();
    let deployed_b0 = eval(&sim, 0);
    let deployed_b1 = eval(&sim, 1);
    assert_eq!(
        standing.z - deployed_b0.z,
        420,
        "deployed infantry without posture keys must use the weapon FLH, not standing Burst0"
    );
    assert_ne!(
        deployed_b0, deployed_b1,
        "fallback weapon FLH still mirrors lateral offset on odd burst"
    );
}

//! Tech Hospital and Machine Shop self-heal (issue #1219).
//!
//! Pins the four house counters and both `AI_Update` arms against the retail
//! bodies read with `tools/native_inspect`:
//!
//! - `BuildingClass::OnConstructionComplete` adds `InfantryGainSelfHeal`
//!   (`+0x1564`) to house `+0x164` and `UnitsGainSelfHeal` (`+0x1568`) to house
//!   `+0x168` (`0x00446382..0x004463B4`).
//! - `BuildingClass::Limbo` subtracts both and clamps at zero
//!   (`0x004459AE..0x004459CA`).
//! - `BuildingClass::ChangeOwner` moves both, gated on the building's own
//!   `+0x6E4` placed byte (`0x00448AC8..0x00448B04`).
//! - `TechnoClass::AI_Update` heals the non-organic arm every
//!   `SelfHealUnitFrames` (`Rules+0x38`) by `SelfHealUnitAmount` (`+0x3C`)
//!   times the house count, and the `Organic=` arm every
//!   `SelfHealInfantryFrames` (`Rules+0x30`) by `SelfHealInfantryAmount`
//!   (`+0x34`) times its count, both clamped at full strength.

use super::*;
use crate::sim::world::techno_ai::common_body::house_self_heal_step;
use crate::map::playfield::PlayfieldBounds;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::world::sim_combat_commit::terrain_cell_level;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_house_ownership::remove_old_owner_self_heal;

/// Stock shapes: a `[CAMACH]`-style machine shop and a `[CATHOSP]`-style
/// hospital carry the gain keys; the four `[General]` keys hold the retail
/// values. `[E1]` is an organic infantry and `[MTNK]` a non-organic vehicle.
///
/// The last three types pin the class admission the two arms share: `[ORCA]` is
/// an Aircraft, `[NAPOWR]` a Structure that even authors `Organic=yes`, and
/// `[E2]` an Infantry that authors `Organic=no`.
fn rules_with(general_extra: &str, type_extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nRepairRate=.016\n{general_extra}\nSelfHealInfantryFrames=50\n\
         SelfHealInfantryAmount=20\nSelfHealUnitFrames=75\nSelfHealUnitAmount=5\n\
         [InfantryTypes]\n0=E1\n1=E2\n\
         [VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n0=ORCA\n\
         [BuildingTypes]\n0=GACNST\n1=CAHOSP\n2=CAMACH\n3=NAPOWR\n\
         [E1]\nStrength=125\nSpeed=4\nCost=100\n\
         [E2]\nStrength=125\nSpeed=4\nCost=100\nOrganic=no\n\
         [MTNK]\nStrength=300\nSpeed=7\nCost=700\nROT=5\n\
         [ORCA]\nStrength=200\nSpeed=14\nCost=1200\n\
         [GACNST]\nStrength=1000\nCost=2000\nFoundation=4x4\n\
         [CAHOSP]\nStrength=800\nCost=1000\nFoundation=2x2\nInfantryGainSelfHeal=1\n\
         [CAMACH]\nStrength=800\nCost=1000\nFoundation=2x2\nUnitsGainSelfHeal=1\n\
         [NAPOWR]\nStrength=750\nCost=800\nFoundation=2x2\nOrganic=yes\n\
         [Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         {type_extra}\n"
    )))
    .expect("self-heal rules")
}

fn rules() -> RuleSet {
    rules_with("", "")
}

fn scene() -> (Simulation, RuleSet, InternedId) {
    scene_with(rules())
}

fn scene_with(rules: RuleSet) -> (Simulation, RuleSet, InternedId) {
    let mut sim = Simulation::with_seed(0x5E1F_4EA1);
    sim.test_parts_mut().fog.set_width_for_test(64);
    sim.test_parts_mut().fog.set_height_for_test(64);
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_normalized_local_size(
        64, 2, 2, 56, 52,
    )));
    intern_rule_type_ids(&mut sim.test_parts_mut().interner, &rules);
    let owner = sim.test_parts_mut().interner.intern("Soviet");
    sim.test_parts_mut().houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    (sim, rules, owner)
}

fn phobos_rules(general_extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos=yes\nRepairRate=.016\n{general_extra}\n\
         SelfHealInfantryFrames=50\nSelfHealInfantryAmount=20\n\
         SelfHealUnitFrames=75\nSelfHealUnitAmount=5\n\
         [InfantryTypes]\n0=E1\n1=E2\n2=E3\n\
         [VehicleTypes]\n0=MTNK\n1=MTNK2\n\
         [AircraftTypes]\n0=ORCA\n1=ORCA2\n\
         [BuildingTypes]\n0=GACNST\n1=HOSP1\n2=HOSP2\n3=HOSP3\n4=SHOP1\n\
         [E1]\nStrength=125\nSpeed=4\nCost=100\n\
         [E2]\nStrength=125\nSpeed=4\nCost=100\nSelfHealGainType=noheal\n\
         [E3]\nStrength=125\nSpeed=4\nCost=100\nSelfHealGainType=units\n\
         [MTNK]\nStrength=300\nSpeed=7\nCost=700\nROT=5\nOrganic=no\n\
         [MTNK2]\nStrength=300\nSpeed=7\nCost=700\nROT=5\nOrganic=yes\n\
         [ORCA]\nStrength=200\nSpeed=14\nCost=1200\n\
         [ORCA2]\nStrength=200\nSpeed=14\nCost=1200\nSelfHealGainType=infantry\n\
         [GACNST]\nStrength=1000\nCost=2000\nFoundation=4x4\n\
         [HOSP1]\nStrength=800\nCost=1000\nFoundation=2x2\nInfantryGainSelfHeal=1\n\
         [HOSP2]\nStrength=800\nCost=1000\nFoundation=2x2\nInfantryGainSelfHeal=2\n\
         [HOSP3]\nStrength=800\nCost=1000\nFoundation=2x2\nInfantryGainSelfHeal=3\n\
         [SHOP1]\nStrength=800\nCost=1000\nFoundation=2x2\nUnitsGainSelfHeal=1\n\
         [Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .expect("Phobos self-heal rules")
}

fn phobos_scene(general_extra: &str) -> (Simulation, RuleSet, InternedId) {
    let rules = phobos_rules(general_extra);
    let scene = scene_with(rules);
    assert!(scene.1.phobos());
    scene
}

/// A Phobos building whose `ActiveAnim` and `ActiveAnimDamaged` are real bound
/// anims, so the `ToggleDamagedAnims` arm can be observed through slot 3.
const BUILDING_ART_INI: &str = "[B]\nActiveAnim=N\nActiveAnimDamaged=D\n\
     [N]\nLoopCount=-1\nRate=150\n[D]\nLoopCount=-1\nRate=150\n";

fn building_art_rules(ini: &str) -> RuleSet {
    let art_ini = IniFile::from_str(BUILDING_ART_INI);
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(ini),
        &art_ini,
        &[],
    )
    .expect("Phobos building art rules");
    // `slot_test_fixture` installs the same registry explicitly; the fixed
    // process above leaves building anim slots unresolved without it.
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
    for name in ["N", "D"] {
        art.bind_anim_frame_count_for_test(name, 40);
    }
    rules.install_art_data(art);
    rules
}

fn phobos_building_art_rules(condition_yellow: &str, amount: i32) -> RuleSet {
    building_art_rules(&format!(
        "[General]\nPhobos=yes\n\
         SelfHealUnitFrames=1\nSelfHealUnitAmount={amount}\n\
         [AudioVisual]\nConditionYellow={condition_yellow}\n\
         [BuildingTypes]\n0=B\n\
         [B]\nStrength=100\nCost=1000\nFoundation=1x1\n\
         SelfHealGainType=units\nUnitsGainSelfHeal=1\n\
         [Animations]\n0=N\n1=D\n"
    ))
}

/// A stock `SelfHealing=yes` building: no house gain key and no
/// `SelfHealGainType`, so only `self_heal_step`'s +1 pulse reaches it.
fn stock_self_healing_building_art_rules(condition_yellow: &str) -> RuleSet {
    building_art_rules(&format!(
        "[General]\nPhobos=yes\nRepairRate=1\n\
         [AudioVisual]\nConditionYellow={condition_yellow}\n\
         [BuildingTypes]\n0=B\n\
         [B]\nStrength=100\nCost=1000\nFoundation=1x1\nSelfHealing=yes\n\
         [Animations]\n0=N\n1=D\n"
    ))
}

fn run_heal(sim: &mut Simulation, rules: &RuleSet, id: u64) -> bool {
    sim.object_ai_visit_one(id, Some(rules), &mut ObjectAiCtx::default());
    let Some(entity) = sim.entities().get(id) else {
        return false;
    };
    !entity.building_art.damage_state_active()
}

fn self_heal_contributors(
    sim: &Simulation,
    owner: InternedId,
    arm: crate::sim::self_heal::SelfHealArm,
    rules: &RuleSet,
) -> i32 {
    crate::sim::self_heal::contributor_count(
        &sim.test_parts().interner,
        &sim.test_parts().session,
        &sim.test_parts().houses,
        &sim.test_parts().house_alliances,
        owner,
        arm,
        rules,
        None,
    )
}

/// A cell that admits a structure, taken from the fixture's playfield.
fn free_cell(sim: &Simulation) -> (u16, u16) {
    let bounds = sim.playfield_bounds().unwrap();
    (8u16..56)
        .flat_map(|ry| (8u16..56).map(move |rx| (rx, ry)))
        .find(|&(rx, ry)| bounds.contains_height_aware_packed(rx.into(), ry.into(), 0, 0))
        .expect("interior mode-one cell")
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, type_id: &str) -> u64 {
    let (rx, ry) = free_cell(sim);
    sim.spawn_object_at_height(type_id, "Soviet", rx, ry, 0, 0, rules)
        .expect("spawn")
}

#[test]
fn the_old_owners_share_requires_the_placed_byte() {
    let (mut sim, rules, owner) = scene();
    let hospital = spawn(&mut sim, &rules, "CAHOSP");
    assert_eq!(sim.test_parts().houses[&owner].self_heal_infantry(), 1);

    // `+0x6E4` clear: both arms of `0x00448AC8`/`0x00448B0A` return before
    // touching a counter, even though the type's count is non-zero.
    sim.test_parts_mut().substrate
        .entities
        .get_mut(hospital)
        .unwrap()
        .building_art
        .set_actually_placed_for_test(false);
    { let __tp = sim.test_parts_mut(); remove_old_owner_self_heal(
        &*__tp.substrate.entities,
        &*__tp.interner,
        __tp.houses,
        hospital,
        owner,
        &rules,
    ) };
    assert_eq!(
        sim.test_parts().houses[&owner].self_heal_infantry(),
        1,
        "the old house keeps its count while the building is not placed"
    );
}

/// A Structure and an Aircraft reach neither arm, whatever their type's
/// `Organic` byte says: `0x006FA7B9` requires `WhatAmI()==1` for the units arm
/// and `0x006FA8B5` requires it again for the hospital arm, so a class that is
/// neither Infantry nor Unit leaves at `0x006FA941`.
#[test]
fn only_infantry_and_units_reach_a_house_heal_arm() {
    let (mut sim, rules, owner) = scene();
    // Stock both counters, and make the structure's type author Organic=yes:
    // the class admission is what must exclude it, not the Organic byte.
    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(1, 1);
    let plant = spawn(&mut sim, &rules, "NAPOWR");
    let aircraft = spawn(&mut sim, &rules, "ORCA");
    for id in [plant, aircraft] {
        sim.test_parts_mut().substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(40);
    }

    sim.test_parts_mut().session.set_binary_frame_for_test(150); // divisible by both 50 and 75
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
        &*__tp.interner,
        &*__tp.session,
        __tp.substrate,
        &*__tp.houses,
        &*__tp.house_alliances,
        &*__tp_map.resolved_terrain,
        plant,
        &rules,
    ) };
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
        &*__tp.interner,
        &*__tp.session,
        __tp.substrate,
        &*__tp.houses,
        &*__tp.house_alliances,
        &*__tp_map.resolved_terrain,
        aircraft,
        &rules,
    ) };
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(plant).unwrap().health.current(),
        40,
        "a Structure never house-heals, Organic=yes included"
    );
    assert_eq!(
        sim.test_parts().substrate
            .entities
            .get(aircraft)
            .unwrap()
            .health
            .current(),
        40,
        "an Aircraft never house-heals"
    );
}

/// Phobos `TechnoExt::ApplyGainedSelfHeal` (`Body.Update.cpp`): a building that
/// was damaged and now stands above `ConditionYellow` calls
/// `ToggleDamagedAnims(false)`, returning slot 3 to its normal animation.
#[test]
fn phobos_self_heal_clears_building_damaged_anims_above_the_band() {
    let (mut sim, rules, owner) = scene_with(phobos_building_art_rules(".25", 10));
    let building = spawn(&mut sim, &rules, "B");
    assert_eq!(sim.test_parts().houses[&owner].self_heal_units(), 1);

    let normal = sim
        .set_building_anim_slot(building, 3, false, false, 0, &rules)
        .expect("the ActiveAnim slot is bound");
    sim.test_parts_mut().substrate
        .entities
        .get_mut(building)
        .unwrap()
        .health
        .set_for_test(20);
    sim.refresh_building_damage_state(building, &rules);
    let damaged = sim
        .entities()
        .get(building)
        .unwrap()
        .building_art
        .anim_slots()[3]
        .expect("the damaged ActiveAnim slot is bound");
    assert!(
        sim.entities()
            .get(building)
            .unwrap()
            .building_art
            .damage_state_active()
    );
    assert_ne!(damaged, normal, "the damage arm replaced the normal anim");

    sim.test_parts_mut().session.set_binary_frame_for_test(0);
    let refreshed = run_heal(&mut sim, &rules, building);
    let health_after = sim.entities().get(building).unwrap().health.current();
    let category = sim.entities().get(building).unwrap().category();
    assert!(
        refreshed,
        "a damaged building above the band asks for ToggleDamagedAnims(false); \
         health_after={health_after}, category={category:?}, \
         units_contributors={}",
        self_heal_contributors(
            &sim,
            owner,
            crate::sim::self_heal::SelfHealArm::Units,
            &rules
        )
    );
    assert_eq!(sim.entities().get(building).unwrap().health.current(), 30);
    let art = &sim.entities().get(building).unwrap().building_art;
    assert!(
        !art.damage_state_active(),
        "the building left the damage arm"
    );
    assert_ne!(
        art.anim_slots()[3],
        Some(damaged),
        "slot 3 no longer holds the damaged anim"
    );
}

/// The `GetHeight() < -10` arm forces the normal animation even while health
/// still reads damaged, so this is `ToggleDamagedAnims(false)`, not a health
/// refresh.
#[test]
fn phobos_self_heal_forces_normal_art_below_minus_ten_in_the_band() {
    let (mut sim, rules, owner) = scene_with(phobos_building_art_rules(".50", 1));
    let building = spawn(&mut sim, &rules, "B");
    assert_eq!(sim.test_parts().houses[&owner].self_heal_units(), 1);
    sim.test_parts_mut().substrate
        .entities
        .get_mut(building)
        .unwrap()
        .health
        .set_for_test(40);
    sim.refresh_building_damage_state(building, &rules);
    assert!(
        sim.entities()
            .get(building)
            .unwrap()
            .building_art
            .damage_state_active()
    );
    sim.test_parts_mut().substrate
        .entities
        .get_mut(building)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(-20));

    sim.test_parts_mut().session.set_binary_frame_for_test(0);
    assert!(
        run_heal(&mut sim, &rules, building),
        "the below-minus-ten arm asks for ToggleDamagedAnims(false)"
    );
    assert_eq!(
        sim.entities().get(building).unwrap().health.current(),
        41,
        "health still reads damaged"
    );
    assert!(
        !sim.entities()
            .get(building)
            .unwrap()
            .building_art
            .damage_state_active(),
        "the height arm cleared the damage art without a health crossing"
    );
}

/// Phobos `Hooks.BugFixes.cpp:500` hooks the stock `SelfHealing=yes` tail at
/// `0x6FA781` and calls `ToggleDamagedAnims(false)` without a pre-heal damage
/// gate. This exercises the stock +1 through the production AI path.
#[test]
fn phobos_stock_self_healing_building_clears_damaged_anims_through_production_ai() {
    let (mut sim, rules, _) = scene_with(stock_self_healing_building_art_rules(".50"));
    let building = spawn(&mut sim, &rules, "B");
    sim.set_building_anim_slot(building, 3, false, false, 0, &rules)
        .expect("the ActiveAnim slot is bound");
    sim.test_parts_mut().substrate
        .entities
        .get_mut(building)
        .unwrap()
        .health
        .set_for_test(50);
    sim.refresh_building_damage_state(building, &rules);
    assert!(
        sim.entities()
            .get(building)
            .unwrap()
            .building_art
            .damage_state_active()
    );

    sim.test_parts_mut().session.set_binary_frame_for_test(0);
    sim.object_ai_visit_one(building, Some(&rules), &mut ObjectAiCtx::default());

    assert_eq!(
        sim.entities().get(building).unwrap().health.current(),
        51,
        "the stock SelfHealing=yes arm adds one"
    );
    assert!(
        !sim.entities()
            .get(building)
            .unwrap()
            .building_art
            .damage_state_active(),
        "the stock tail crossed ConditionYellow and the Phobos hook cleared the art"
    );
}

/// An Infantry whose type authors `Organic=no` still takes the hospital arm and
/// never the units arm: `0x006FA8A9` tests `WhatAmI()==0xF` and jumps straight
/// to the cadence test at `0x006FA8D2`, before the `Organic` read at
/// `0x006FA8CE`.
#[test]
fn an_organic_no_infantry_takes_the_hospital_arm() {
    let (mut sim, rules, owner) = scene();
    let man = spawn(&mut sim, &rules, "E2");
    assert!(
        !rules.object("E2").unwrap().organic,
        "the fixture this pins is an Organic=no infantry"
    );
    sim.test_parts_mut().substrate
        .entities
        .get_mut(man)
        .unwrap()
        .health
        .set_for_test(100);

    // The hospital counter alone: 20 x 1 on the 50-frame cadence.
    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(1, 0);
    sim.test_parts_mut().session.set_binary_frame_for_test(150);
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
        &*__tp.interner,
        &*__tp.session,
        __tp.substrate,
        &*__tp.houses,
        &*__tp.house_alliances,
        &*__tp_map.resolved_terrain,
        man,
        &rules,
    ) };
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(man).unwrap().health.current(),
        120,
        "0x006FA8A9 admits Infantry before reading Organic"
    );

    // The machine-shop counter alone must do nothing for it.
    let house = sim.test_parts_mut().houses.get_mut(&owner).unwrap();
    house.revoke_self_heal(1, 0);
    house.grant_self_heal(0, 1);
    sim.test_parts_mut().substrate
        .entities
        .get_mut(man)
        .unwrap()
        .health
        .set_for_test(100);
    sim.test_parts_mut().session.set_binary_frame_for_test(300);
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
        &*__tp.interner,
        &*__tp.session,
        __tp.substrate,
        &*__tp.houses,
        &*__tp.house_alliances,
        &*__tp_map.resolved_terrain,
        man,
        &rules,
    ) };
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(man).unwrap().health.current(),
        100,
        "an Infantry never takes the units arm, Organic=no included"
    );
}

/// `bl` is set for `Health >= Strength` (`0x006FA7A2`, `jl` past the set) and
/// for `Health == 0` (`0x006FA7AC`, against the `ebp` zeroed at `0x006F9E58`),
/// and either arm leaves before its heal block (`0x006FA7DA`, `0x006FA8D2`).
#[test]
fn an_over_strength_or_dead_object_never_heals() {
    let (mut sim, rules, owner) = scene();
    let tank = spawn(&mut sim, &rules, "MTNK");
    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(0, 1);

    // Above Strength: the native skips the whole block, so nothing pulls the
    // object back down to Strength.
    sim.test_parts_mut().substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .health
        .set_for_test(320);
    sim.test_parts_mut().session.set_binary_frame_for_test(75);
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
        &*__tp.interner,
        &*__tp.session,
        __tp.substrate,
        &*__tp.houses,
        &*__tp.house_alliances,
        &*__tp_map.resolved_terrain,
        tank,
        &rules,
    ) };
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(tank).unwrap().health.current(),
        320,
        "an over-strength object is skipped, not clamped down"
    );

    // Zero Health: a crashing object keeps zero; the heal block never runs.
    sim.test_parts_mut().substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .health
        .set_for_test(0);
    sim.test_parts_mut().session.set_binary_frame_for_test(150);
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
        &*__tp.interner,
        &*__tp.session,
        __tp.substrate,
        &*__tp.houses,
        &*__tp.house_alliances,
        &*__tp_map.resolved_terrain,
        tank,
        &rules,
    ) };
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(tank).unwrap().health.current(),
        0,
        "0x006FA7AC rejects a zero-Health object"
    );
}

#[test]
fn the_heal_stops_at_full_strength() {
    let (mut sim, rules, owner) = scene();
    let tank = spawn(&mut sim, &rules, "MTNK");
    let strength = rules.object("MTNK").unwrap().strength;
    sim.test_parts_mut().substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .health
        .set_for_test(strength - 3);
    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(0, 2);

    sim.test_parts_mut().session.set_binary_frame_for_test(75);
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
        &*__tp.interner,
        &*__tp.session,
        __tp.substrate,
        &*__tp.houses,
        &*__tp.house_alliances,
        &*__tp_map.resolved_terrain,
        tank,
        &rules,
    ) };
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(tank).unwrap().health.current(),
        strength,
        "0x6FA852 clamps the added step to Strength - Health"
    );

    sim.test_parts_mut().session.set_binary_frame_for_test(150);
    { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
        &*__tp.interner,
        &*__tp.session,
        __tp.substrate,
        &*__tp.houses,
        &*__tp.house_alliances,
        &*__tp_map.resolved_terrain,
        tank,
        &rules,
    ) };
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(tank).unwrap().health.current(),
        strength,
        "a full-strength object never overshoots"
    );
}

/// Phobos `ApplyGainedSelfHeal` counts building values, not placement bits:
/// three hospitals' `InfantryGainSelfHeal=1` make three steps, and a cap of
/// two stops the walk after the second.
#[test]
fn phobos_cap_limits_the_summed_building_count() {
    let (mut sim, rules, owner) = phobos_scene("InfantryGainSelfHealCap=2");
    let man = spawn(&mut sim, &rules, "E1");
    sim.test_parts_mut().substrate
        .entities
        .get_mut(man)
        .unwrap()
        .health
        .set_for_test(80);
    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(3, 0);
    sim.test_parts_mut().session.set_binary_frame_for_test(50);
    run_heal(&mut sim, &rules, man);

    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(man).unwrap().health.current(),
        120,
        "20 x min(3, cap 2) from 80, not the stock 0/1 counter gate"
    );
}

/// A set cap is `max(value, 1)`; zero and negative values still allow the
/// first contributing building to heal.
#[test]
fn phobos_zero_cap_still_heals_one_step() {
    let (mut sim, rules, owner) = phobos_scene("InfantryGainSelfHealCap=0");
    let man = spawn(&mut sim, &rules, "E1");
    sim.test_parts_mut().substrate
        .entities
        .get_mut(man)
        .unwrap()
        .health
        .set_for_test(100);
    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(1, 0);
    sim.test_parts_mut().session.set_binary_frame_for_test(50);
    run_heal(&mut sim, &rules, man);

    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(man).unwrap().health.current(),
        120,
        "max(0, 1) contributes one 20-point infantry step"
    );
}

/// `SelfHealGainType` replaces the class default: `noheal` refuses the
/// hospital arm a plain Infantry would receive, and `units` moves an Infantry
/// onto the machine-shop count and cadence.
#[test]
fn phobos_self_heal_gain_type_replaces_the_class_default() {
    let (mut sim, rules, owner) = phobos_scene("");
    let refused = spawn(&mut sim, &rules, "E2");
    let moved = spawn(&mut sim, &rules, "E3");
    for id in [refused, moved] {
        sim.test_parts_mut().substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(100);
    }
    let house = sim.test_parts_mut().houses.get_mut(&owner).unwrap();
    house.grant_self_heal(1, 1);
    sim.test_parts_mut().session.set_binary_frame_for_test(150);
    run_heal(&mut sim, &rules, refused);
    run_heal(&mut sim, &rules, moved);

    assert_eq!(
        sim.test_parts().substrate
            .entities
            .get(refused)
            .unwrap()
            .health
            .current(),
        100,
        "explicit noheal refuses the hospital arm"
    );
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(moved).unwrap().health.current(),
        105,
        "explicit units uses SelfHealUnitAmount x the units count"
    );
}

/// Unset values keep Phobos' class defaults: an organic Vehicle takes the
/// infantry arm, a non-organic Vehicle the units arm, and an Aircraft neither
/// unless its type names one.
#[test]
fn phobos_default_arms_follow_category_and_organic() {
    let (mut sim, rules, owner) = phobos_scene("");
    let organic = spawn(&mut sim, &rules, "MTNK2");
    let plain = spawn(&mut sim, &rules, "MTNK");
    let aircraft = spawn(&mut sim, &rules, "ORCA");
    let explicit = spawn(&mut sim, &rules, "ORCA2");
    for id in [organic, plain, aircraft, explicit] {
        sim.test_parts_mut().substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(100);
    }
    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(1, 1);
    sim.test_parts_mut().session.set_binary_frame_for_test(150);
    for id in [organic, plain, aircraft, explicit] {
        run_heal(&mut sim, &rules, id);
    }

    assert_eq!(
        sim.test_parts().substrate
            .entities
            .get(organic)
            .unwrap()
            .health
            .current(),
        120,
        "Organic=yes Vehicle defaults to the infantry arm"
    );
    assert_eq!(
        sim.test_parts_mut().substrate.entities.get(plain).unwrap().health.current(),
        105,
        "non-organic Vehicle defaults to the units arm"
    );
    assert_eq!(
        sim.test_parts().substrate
            .entities
            .get(aircraft)
            .unwrap()
            .health
            .current(),
        100,
        "Aircraft has no default arm"
    );
    assert_eq!(
        sim.test_parts().substrate
            .entities
            .get(explicit)
            .unwrap()
            .health
            .current(),
        120,
        "an explicit infantry arm reaches an Aircraft"
    );
}

/// Phobos asks the contributing house's own ally mask about the owner, applies
/// the passive gate to the owner, and in campaign excludes player-controlled
/// houses from the ally arm.
#[test]
fn phobos_sharing_is_directional_and_gated() {
    use crate::sim::self_heal::SelfHealArm;
    use std::collections::BTreeSet;

    let (mut sim, mut rules, owner) = phobos_scene("");
    let ally = sim.test_parts_mut().interner.intern("Allied");
    sim.test_parts_mut().houses
        .register(HouseState::new(ally, 1, None, false, 0, 10));
    sim.test_parts_mut().houses.get_mut(&ally).unwrap().grant_self_heal(2, 0);
    sim.house_alliances_mut_for_test()
        .insert("ALLIED".to_owned(), BTreeSet::from(["SOVIET".to_owned()]));
    rules.general.gain_self_heal_from_allies = true;
    assert_eq!(
        self_heal_contributors(&sim, owner, SelfHealArm::Infantry, &rules),
        2,
        "contributor Allied has owner Soviet in its own ally mask"
    );

    sim.house_alliances_mut_for_test().clear();
    sim.house_alliances_mut_for_test()
        .insert("SOVIET".to_owned(), BTreeSet::from(["ALLIED".to_owned()]));
    assert_eq!(
        self_heal_contributors(&sim, owner, SelfHealArm::Infantry, &rules),
        0,
        "the owner's reverse mask is not asked"
    );

    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(1, 0);
    rules.general.gain_self_heal_from_allies = false;
    rules.general.gain_self_heal_allow_multiplay_passive = false;
    sim.test_parts_mut().houses
        .get_mut(&owner)
        .unwrap()
        .set_multiplay_passive_for_test(true);
    assert_eq!(
        self_heal_contributors(&sim, owner, SelfHealArm::Infantry, &rules),
        0,
        "a passive owner neither heals nor shows a pip"
    );

    sim.test_parts_mut().houses
        .get_mut(&owner)
        .unwrap()
        .set_multiplay_passive_for_test(false);
    sim.test_parts_mut().houses
        .get_mut(&owner)
        .unwrap()
        .set_player_control_for_test(true);
    sim.test_parts_mut().houses
        .get_mut(&ally)
        .unwrap()
        .set_player_control_for_test(true);
    sim.house_alliances_mut_for_test()
        .insert("ALLIED".to_owned(), BTreeSet::from(["SOVIET".to_owned()]));
    rules.general.gain_self_heal_allow_multiplay_passive = true;
    rules.general.gain_self_heal_from_player_control = true;
    assert_eq!(
        self_heal_contributors(&sim, owner, SelfHealArm::Infantry, &rules),
        3,
        "campaign player-control sharing admits the ally's buildings"
    );

    rules.general.gain_self_heal_from_player_control = false;
    rules.general.gain_self_heal_from_allies = true;
    assert_eq!(
        self_heal_contributors(&sim, owner, SelfHealArm::Infantry, &rules),
        1,
        "campaign ally sharing excludes player-controlled houses"
    );

    sim.test_parts_mut().houses
        .get_mut(&ally)
        .unwrap()
        .set_player_control_for_test(false);
    assert_eq!(
        self_heal_contributors(&sim, owner, SelfHealArm::Infantry, &rules),
        3,
        "a non-player-controlled ally contributes through the ally arm"
    );
}

/// Phobos' `hasSelfHeal` tests each house for a value `> 0`; it does not ask
/// whether the signed sum is positive. A negative contributor must not hide a
/// positive owner or ally from the pip.
#[test]
fn phobos_pip_uses_any_positive_house_not_the_signed_sum() {
    use crate::sim::self_heal::{SelfHealArm, has_positive_contributor};
    use std::collections::BTreeSet;

    let (mut sim, mut rules, owner) = phobos_scene("");
    let ally = sim.test_parts_mut().interner.intern("Allied");
    sim.test_parts_mut().houses
        .register(HouseState::new(ally, 1, None, false, 0, 10));
    sim.house_alliances_mut_for_test()
        .insert("ALLIED".to_owned(), BTreeSet::from(["SOVIET".to_owned()]));
    rules.general.gain_self_heal_from_allies = true;

    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(1, 0);
    sim.test_parts_mut().houses.get_mut(&ally).unwrap().grant_self_heal(-2, 0);
    assert_eq!(
        self_heal_contributors(&sim, owner, SelfHealArm::Infantry, &rules),
        -1,
        "the signed sum is negative"
    );
    assert!(
        has_positive_contributor(
            &sim.test_parts().interner,
            &sim.test_parts().session,
            &sim.test_parts().houses,
            &sim.test_parts().house_alliances,
            owner,
            SelfHealArm::Infantry,
            &rules,
        ),
        "the owner's positive counter still draws the pip"
    );

    sim.test_parts_mut().houses.get_mut(&owner).unwrap().grant_self_heal(-3, 0);
    sim.test_parts_mut().houses.get_mut(&ally).unwrap().grant_self_heal(5, 0);
    assert_eq!(
        self_heal_contributors(&sim, owner, SelfHealArm::Infantry, &rules),
        1,
        "the signed sum is positive because of the ally"
    );
    assert!(
        has_positive_contributor(
            &sim.test_parts().interner,
            &sim.test_parts().session,
            &sim.test_parts().houses,
            &sim.test_parts().house_alliances,
            owner,
            SelfHealArm::Infantry,
            &rules,
        ),
        "the ally's positive counter still draws the pip"
    );
}

/// Native IDIV6FA7EE/6FA8E2 raises interrupt0 before either HasSelfHeal
/// query, including count0; VERA carries on without the heal. Missing keys
/// are covered separately above.
#[test]
fn authored_house_self_heal_divide_faults_carry_on_without_a_heal() {
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/self_heal_status.json");
    let mut checked = 0;
    for row in native["divide_controls"].as_array().unwrap() {
        if row["path"] != "ai" {
            continue;
        }
        let (mut sim, mut rules, owner) = scene();
        let name = row["type_name"].as_str().unwrap();
        let infantry = name == "E1";
        if row["house_count"] == 1 {
            spawn(&mut sim, &rules, if infantry { "CAHOSP" } else { "CAMACH" });
        }
        let actor = spawn(&mut sim, &rules, name);
        sim.test_parts_mut().substrate
            .entities
            .get_mut(actor)
            .unwrap()
            .health
            .set_for_test(row["health_before"].as_i64().unwrap() as i32);
        let period = row["period"].as_i64().unwrap() as i32;
        if infantry {
            rules.general.self_heal_infantry_frames = period;
        } else {
            rules.general.self_heal_unit_frames = period;
        }
        sim.test_parts_mut().session
            .set_binary_frame_for_test(row["binary_frame"].as_i64().unwrap() as u32);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            { let __tp = sim.test_parts_owners_mut(); let __tp_map = __tp.map.test_parts_mut(); house_self_heal_step(
                &*__tp.interner,
                &*__tp.session,
                __tp.substrate,
                &*__tp.houses,
                &*__tp.house_alliances,
                &*__tp_map.resolved_terrain,
                actor,
                &rules,
            ) };
        }));
        assert_eq!(row["fault"]["interrupt"], 0);
        assert!(result.is_ok(), "{row}");
        assert_eq!(
            sim.entities().get(actor).unwrap().health.current(),
            row["health_after"].as_i64().unwrap() as i32,
        );
        let count = if infantry {
            sim.test_parts().houses[&owner].self_heal_infantry()
        } else {
            sim.test_parts().houses[&owner].self_heal_units()
        };
        assert_eq!(i64::from(count), row["house_count"].as_i64().unwrap());
        checked += 1;
    }
    assert_eq!(checked, 6);
}

/// The same mechanism on a **real retail map**, so the keys come from the
/// production map loader rather than an inline fixture.
///
/// `Arena.mmx` is a stock map that places a Tech Hospital (`[CATHOSP]`,
/// `InfantryGainSelfHeal=1`). The test reads that building's parsed rules, then
/// runs an owned hospital plus a damaged G.I. through the production AI stage
/// and watches the health move on the `SelfHealInfantryFrames` cadence.
///
/// Ignored by default: it needs the retail install. Run it with
/// `RA2_DIR=<install> cargo test -p vera20k-core --lib \
///  world::techno_ai::selfheal_tests::the_mechanism_runs_on_a_real_map -- --ignored`.
#[test]
#[ignore = "needs a retail install; set RA2_DIR and pass --ignored"]
fn the_mechanism_runs_on_a_real_map() {
    let dir = std::env::var("RA2_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            crate::test_fixture::game_config()
                .ok()
                .map(|config| config.paths.ra2_dir)
        })
        .expect("set RA2_DIR (or [Paths] GameDir in VERA.INI) to run this test");
    let mut scene = crate::headless_scenario::load(&dir, "Arena.mmx", 0x5E1F_4EA1)
        .expect("load the retail map");
    let runtime = &mut scene.runtime;

    // The map's own Tech Hospital proves the production loader parsed the key.
    let has_hospital = runtime
        .simulation
        .entities()
        .values()
        .any(|entity| runtime.simulation.resolve(entity.type_ref()) == "CATHOSP");
    assert!(
        has_hospital,
        "Arena.mmx should place a Tech Hospital for this test"
    );
    {
        let parses_gain = runtime.resources.rules.object("CATHOSP").unwrap();
        assert_eq!(
            parses_gain.infantry_gain_self_heal, 1,
            "the production loader must read InfantryGainSelfHeal from retail rules"
        );
        assert_eq!(parses_gain.units_gain_self_heal, 0);
    }

    let owner = runtime.simulation.test_parts().session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let cadence = runtime.resources.rules.general.self_heal_infantry_frames;
    assert_eq!(cadence, 50, "retail SelfHealInfantryFrames");

    // A cell the production placement check admits, then a neighbouring cell at
    // the same terrain level for the G.I.
    let site = {
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let registry = Some(runtime.resources.rules.overlay_registry());
        let hospital = rules.object("CATHOSP").unwrap();
        (6i16..70)
            .flat_map(|ry| (6i16..70).map(move |rx| (rx, ry)))
            .find(|&(rx, ry)| {
                terrain_cell_level(sim.test_parts().map.resolved_terrain.as_ref(), rx as u16, ry as u16)
                    .is_some()
                    && crate::sim::build_site::can_place_building_at(
                        sim.playfield_bounds(),
                        sim.object_placement_scope_depth(),
                        &sim.test_parts().substrate.occupancy,
                        &sim.test_parts().substrate.raw_cell_occupation,
                        &sim.test_parts().substrate.entities,
                        &sim.test_parts().interner,
                        &sim.test_parts().terrain_objects,
                        &sim.test_parts().session,
                        &sim.test_parts().debug_tools,
                        &sim.test_parts().houses,
                        sim.test_parts().map.resolved_terrain.as_ref(),
                        sim.test_parts().map.overlay_grid.as_ref(),
                        rules,
                        registry,
                        hospital,
                        (rx, ry),
                        Some(owner),
                        None,
                        None,
                    )
            })
            .expect("a placeable hospital site on the retail map")
    };
    let level = terrain_cell_level(
        runtime.simulation.test_parts().map.resolved_terrain.as_ref(),
        site.0 as u16,
        site.1 as u16,
    )
    .unwrap();

    let (hospital, infantry, strength) = {
        let rules = &runtime.resources.rules;
        let hospital = runtime
            .simulation
            .spawn_object(
                "CATHOSP",
                &owner_name,
                site.0 as u16,
                site.1 as u16,
                0,
                rules,
            )
            .expect("spawn the hospital on an admitted site");
        runtime.simulation.grand_opening(
            hospital,
            false,
            false,
            rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        // Let the production spawn decide where a G.I. is admitted: try the
        // hospital's own cell and near neighbours at the same terrain level.
        let mut infantry = None;
        'place: for distance in 0i16..8 {
            for (rx, ry) in [
                (site.0 + distance, site.1),
                (site.0 - distance, site.1),
                (site.0, site.1 + distance),
                (site.0, site.1 - distance),
            ] {
                if rx <= 0 || ry <= 0 {
                    continue;
                }
                if terrain_cell_level(
                    runtime.simulation.test_parts().map.resolved_terrain.as_ref(),
                    rx as u16,
                    ry as u16,
                ) != Some(level)
                {
                    continue;
                }
                if let Some(id) = runtime.simulation.spawn_object(
                    "E1",
                    &owner_name,
                    rx as u16,
                    ry as u16,
                    0,
                    rules,
                ) {
                    infantry = Some(id);
                    break 'place;
                }
            }
        }
        let infantry = infantry.expect("an admitted cell for the G.I. near the hospital");
        let strength = rules.object("E1").unwrap().strength;
        (hospital, infantry, strength)
    };
    assert_eq!(
        runtime.simulation.test_parts().houses[&owner].self_heal_infantry(),
        1,
        "the opening granted the house its infantry count"
    );
    let _ = hospital;

    runtime
        .simulation
        .test_parts_mut().substrate
        .entities
        .get_mut(infantry)
        .unwrap()
        .health
        .set_for_test(strength / 2);

    // Step real frames; each heal step lands on a cadence multiple.
    let start = strength / 2;
    let mut previous = start;
    let mut heals: Vec<(u32, u32, i32)> = Vec::new();
    for _ in 0..(cadence as usize * 3) {
        let due = runtime.simulation.take_due_commands();
        let before = runtime.simulation.test_parts_mut().session.binary_frame();
        runtime
            .advance_frame(
                &due,
                crate::headless_scenario::SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("frame");
        let after = runtime.simulation.test_parts().session.binary_frame();
        let current = runtime
            .simulation
            .test_parts().substrate
            .entities
            .get(infantry)
            .map(|entity| entity.health.current());
        if let Some(current) = current
            && current != previous
        {
            // The pulse reads the frame the pass runs on, which is the committed
            // counter *before* this advance (0 is itself a cadence multiple).
            heals.push((before, after, current - previous));
            previous = current;
        }
    }
    let current = runtime
        .simulation
        .test_parts().substrate
        .entities
        .get(infantry)
        .expect("the G.I. is alive")
        .health
        .current();
    assert!(
        current > start,
        "the hospital must heal its owner's infantry on a real map: {start} -> {current}"
    );
    assert!(
        !heals.is_empty(),
        "at least one heal step was observed over {} frames",
        cadence as usize * 3
    );
    // Every step lands on a SelfHealInfantryFrames multiple and adds exactly the
    // infantry amount times the house count (1 hospital). `advance_frame` commits
    // the counter late, so the frame the pass read is the one before the advance,
    // except that a pass which starts a frame reads the just-advanced value.
    let amount = runtime.resources.rules.general.self_heal_infantry_amount;
    for (before, after, delta) in &heals {
        let runs_on = if (*before as i32) % cadence == 0 {
            *before
        } else {
            *after
        };
        assert_eq!(
            (runs_on as i32) % cadence,
            0,
            "a heal landed off the SelfHealInfantryFrames cadence (frames {before}->{after})"
        );
        assert_eq!(
            *delta, amount,
            "each step adds SelfHealInfantryAmount at one hospital (frame {runs_on})"
        );
    }
}

//! Radiation sites: periodic damage, building exemption and delays, the
//! Desolator re-fire loop, and Phobos radiation types and colors.

use super::*;

// ---------------------------------------------------------------------------
// Radiation field (substrate Slice 7): periodic foot-unit damage through the
// [Radiation] RadSiteWarhead, building exemption, and the deployed
// self-irradiator (Desolator) re-fire loop.
// ---------------------------------------------------------------------------

/// Desolator-shaped rules: a deployable radiation infantry, a soft infantry
/// victim, a heavy-armor vehicle victim, and a building.
fn radiation_rules() -> RuleSet {
    radiation_rules_with_art(&IniFile::empty())
}

fn radiation_rules_with_art(art: &IniFile) -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "\
[General]\nVeteranArmor=1.5\n\n\
[InfantryTypes]\n0=DESO\n1=E2\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=GAPOWR\n\n\
[DESO]\nStrength=200\nArmor=plate\nSpeed=4\nPrimary=RadBeamWeapon\nSecondary=RadEruptionWeapon\nDeployer=yes\nDeployFire=yes\nImmuneToRadiation=yes\n\n\
[E2]\nStrength=300\nArmor=none\nSpeed=4\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nVeteranAbilities=STRONGER\n\n\
[GAPOWR]\nStrength=750\nArmor=wood\n\n\
[RadBeamWeapon]\nDamage=25\nROF=70\nRange=6\nWarhead=RadSite\n\n\
[RadEruptionWeapon]\nDamage=1\nROF=60\nRange=4\nAreaFire=yes\nWarhead=RadEruptionWarhead\nRadLevel=500\nReport=DesolatorDeploy\n\n\
[RadEruptionWarhead]\nVerses=100%,100%,100%,20%,10%,10%,0%,0%,0%,100%,100%\nInfDeath=7\nRadiation=yes\nCellSpread=10\n\n\
[RadSite]\nVerses=100%,100%,100%,50%,10%,10%,0%,0%,0%,100%,100%\nInfDeath=7\nRadiation=yes\n\n\
[Radiation]\nRadDurationMultiple=1\nRadApplicationDelay=16\nRadLevelMax=500\nRadLevelDelay=90\nRadLevelFactor=.2\nRadSiteWarhead=RadSite\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&ini, art).expect("radiation rules should parse")
}

/// A canonical map is required by Foot's GetCoords -> Map::GetCell lookup.
fn radiation_scene(rules: &RuleSet) -> crate::sim::world::Simulation {
    let mut sim = crate::sim::world::Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim
}

/// Advance the real object visits, including Foot4DA530's radiation prefix
/// before movement. The combat tail alone does not apply periodic radiation.
fn rad_frame(sim: &mut crate::sim::world::Simulation, rules: &RuleSet, binary_frame: u32) {
    sim.session.set_binary_frame_for_test(binary_frame);
    assert!(
        sim.advance_tick(&[], Some(rules), None, None, 100)
            .frame_committed
    );
}

/// A radiation detonation of `rad_level` and `spread` at cell `(rx, ry)` in
/// frame 0.
fn irradiate(
    sim: &mut crate::sim::world::Simulation,
    rules: &RuleSet,
    (rx, ry): (u16, u16),
    rad_level: i32,
    spread: i32,
) {
    irradiate_bound(sim, rules, (rx, ry), rad_level, spread, None);
}

/// A radiation detonation bound to a Phobos `[RadiationTypes]` entry by name.
fn irradiate_bound(
    sim: &mut crate::sim::world::Simulation,
    rules: &RuleSet,
    center: (u16, u16),
    rad_level: i32,
    spread: i32,
    rad_type: Option<&str>,
) {
    irradiate_bound_at(sim, rules, center, rad_level, spread, rad_type, 0);
}

fn irradiate_bound_at(
    sim: &mut crate::sim::world::Simulation,
    rules: &RuleSet,
    (rx, ry): (u16, u16),
    rad_level: i32,
    spread: i32,
    rad_type: Option<&str>,
    frame: u32,
) {
    let mut light_deltas = Vec::new();
    sim.radiation.apply_detonation(
        crate::sim::radiation::RadDetonation {
            rx,
            ry,
            rad_level,
            spread,
            rad_type: rad_type.map(str::to_owned),
            firing_house: None,
            invoker: None,
        },
        frame,
        sim.session.theater(),
        rules,
        sim.map.resolved_terrain.as_ref(),
        &mut light_deltas,
    );
    sim.lighting_sources.apply_radiation_deltas(light_deltas);
}

/// Radiation damage applies only on `frame % RadApplicationDelay == 0`
/// boundaries. Original reader/Foot producer/Object receiver outcomes are
/// pinned in spatial_oracle/radiation_damage_boundary. This checks selected
/// final health/admission, not the known intermediate radiation precision gap.
#[test]
fn rad_damage_fires_on_application_delay_boundary_only() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/radiation_damage_boundary.json",
    ))
    .unwrap();
    let native_row = |frame: u32, armor: u8| {
        native["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["frame"] == frame && row["armor"] == armor)
            .unwrap()
    };
    let rules = radiation_rules();
    for index in 0..11 {
        let verse = f64::from_bits(
            rules
                .warhead("RadSite")
                .unwrap()
                .interaction(crate::rules::armor::ArmorId::from_index(index))
                .multiplier()
                .bits(),
        );
        assert_eq!(
            format!("{:016x}", verse.to_bits()),
            native_row(16, 5)["verses_bits"][index],
            "original RadSite reader, armor{index}"
        );
    }
    let mut sim = radiation_scene(&rules);
    let inf = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("infantry spawns");
    let tank = sim
        .spawn_object("MTNK", "Americans", 6, 5, 0, &rules)
        .expect("tank spawns");
    irradiate(&mut sim, &rules, (5, 5), 500, 2);

    // Original Foot4DA554 skips the application on frame15.
    assert_eq!(native_row(15, 0)["admitted"], false);
    assert_eq!(native_row(15, 5)["admitted"], false);
    rad_frame(&mut sim, &rules, 15);
    assert_eq!(
        i64::from(sim.substrate.entities.health(inf).unwrap().current()),
        native_row(15, 0)["final_health"].as_i64().unwrap()
    );
    assert_eq!(
        i64::from(sim.substrate.entities.health(tank).unwrap().current()),
        native_row(15, 5)["final_health"].as_i64().unwrap()
    );

    // Original spread65B9C0/Cell487CB0/Foot4DA5FA emits base59 at the
    // side cell, while Rust currently emits60. Original 10% reader bits and
    // Object5F5390 nevertheless produce the same selected health295. See
    // the companion's required radiation precision follow-up; no base parity.
    assert_eq!(native_row(16, 0)["admitted"], true);
    assert_eq!(native_row(16, 5)["admitted"], true);
    rad_frame(&mut sim, &rules, 16);
    let inf_hp = sim.substrate.entities.health(inf).unwrap().current();
    let tank_hp = sim.substrate.entities.health(tank).unwrap().current();
    assert_eq!(
        i64::from(inf_hp),
        native_row(16, 0)["final_health"].as_i64().unwrap()
    );
    assert_eq!(
        i64::from(tank_hp),
        native_row(16, 5)["final_health"].as_i64().unwrap()
    );
    // Sourceless damage must not arm retaliation.
    assert!(sim.substrate.entities.attack_target_of(inf).is_none());

    // Frame 17: off-boundary again.
    assert_eq!(native_row(17, 0)["admitted"], false);
    assert_eq!(native_row(17, 5)["admitted"], false);
    rad_frame(&mut sim, &rules, 17);
    assert_eq!(
        sim.substrate.entities.health(inf).unwrap().current(),
        inf_hp
    );
    assert_eq!(
        sim.substrate.entities.health(tank).unwrap().current(),
        tank_hp
    );
}

#[test]
fn gsi_04_07_damage_periodic_radiation_enters_direct_receiver_once() {
    let rules = radiation_rules();
    let mut sim = radiation_scene(&rules);
    let tank = sim
        .spawn_object("MTNK", "Americans", 5, 5, 0, &rules)
        .expect("veteran heavy target spawns");
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .veterancy
        .set_rank_for_test(100);
    irradiate(&mut sim, &rules, (5, 5), 500, 2);

    rad_frame(&mut sim, &rules, 16);
    let target_health = sim.substrate.entities.health(tank).unwrap();
    assert_eq!(
        target_health.current(),
        294,
        "raw 100 / VeteranArmor 1.5 = 66; ftol(66 x heavy 10%) = 6 once"
    );
    assert!(
        sim.substrate.entities.attack_target_of(tank).is_none(),
        "periodic radiation cannot arm retaliation"
    );
    assert!(
        !sim.sound_events.iter().any(|event| matches!(
            event,
            crate::sim::world::SimSoundEvent::UnderAttack { .. }
                | crate::sim::world::SimSoundEvent::AllyUnderAttack { .. }
        )),
        "null source house cannot publish an under-attack notification"
    );
}

/// FootClass::AI skips the radiation application only for an object in the
/// air: vt+0x54 (`0x004DA588`), IsInAir (`0x005F6B90`), a height of at least
/// 208. A paratrooper falls through that line; a Hover unit stays below it.
#[test]
fn radiation_skips_only_objects_in_the_air() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::LocomotorState;

    let rules = radiation_rules();
    let mut sim = radiation_scene(&rules);
    let mut spawn = |kind, rx| {
        sim.spawn_object(kind, "Americans", rx, 5, 0, &rules)
            .expect("victim spawns")
    };
    let high = spawn("E2", 5);
    let low = spawn("E2", 6);
    let crossing = spawn("E2", 7);
    let hover = spawn("MTNK", 4);
    // Foot4DA539 calls TechnoAI first: 6FA655 -> Mission5B3067 ->
    // Object5F3F2C..5F3F52 adds FallRate to Z before IsInAir4DA588.
    // Seed the descent so the actual radiation queries see 208 and 207;
    // a third object crosses the threshold during that same Object AI.
    for (id, height) in [(high, 211), (low, 210), (crossing, 208)] {
        let paratrooper = sim.substrate.entities.get_mut(id).unwrap();
        paratrooper.begin_parachute_fall(height);
        paratrooper.set_fall_rate_for_test(-3);
        // Not the default Teleport, which would take a man radiation scatters
        // to the ground at once.
        paratrooper.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
    }
    sim.substrate.entities.get_mut(hover).unwrap().locomotor =
        Some(LocomotorState::for_test_kind(LocomotorKind::Hover));
    Simulation::set_object_height_unmarked(
        &mut sim.substrate,
        &sim.map.resolved_terrain,
        hover,
        120,
    );
    irradiate(&mut sim, &rules, (5, 5), 500, 2);

    rad_frame(&mut sim, &rules, 16);
    for (id, height) in [(high, 208), (low, 207), (crossing, 205)] {
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .position
                .exact_z_leptons(),
            Some(height),
            "Object AI descends before the radiation query"
        );
    }
    let health = |id| sim.substrate.entities.health(id).unwrap().current();
    assert_eq!(health(high), 300, "in the air at 208");
    assert!(health(low) < 300, "not in the air below 208");
    assert!(
        health(crossing) < 300,
        "the query reads the altitude after this frame's descent"
    );
    assert!(health(hover) < 300, "a hovering unit is not in the air");
}

/// Phobos custom radiation: the stock scene plus a `[RadiationTypes]` entry
/// with its own level cap, factor and warhead, bound by `RadType=`.
fn phobos_radiation_rules() -> RuleSet {
    phobos_radiation_rules_with_art(&IniFile::from_str("[WIDEBLDG]\nFoundation=2x2\n"))
}

fn phobos_radiation_rules_with_art(art: &IniFile) -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "\
[InfantryTypes]\n0=DESO\n1=E2\n\n\
[DESO]\nStrength=200\nArmor=plate\nSpeed=4\nPrimary=RadBeamWeapon\nSecondary=RadEruptionWeapon\nDeployer=yes\nDeployFire=yes\nImmuneToRadiation=yes\n\n\
[E2]\nStrength=300\nArmor=none\nSpeed=4\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\n\
[RadEruptionWeapon]\nDamage=1\nROF=60\nRange=4\nAreaFire=yes\nWarhead=RadEruptionWarhead\nRadLevel=500\nRadType=ToxicField\nReport=DesolatorDeploy\n\n\
[RadEruptionWarhead]\nVerses=100%,100%,100%,20%,10%,10%,0%,0%,0%,100%,100%\nInfDeath=7\nRadiation=yes\nCellSpread=10\n\n\
[BuildingTypes]\n0=GAPOWR\n1=RADBLDG\n2=IRONBLDG\n3=WIDEBLDG\n\n\
[GAPOWR]\nStrength=750\nArmor=wood\n\n\
[RADBLDG]\nStrength=750\nArmor=none\n\n\
[IRONBLDG]\nStrength=750\nArmor=none\nImmuneToRadiation=yes\n\n\
[WIDEBLDG]\nStrength=5000\nArmor=none\n\n\
[Radiation]\nRadDurationMultiple=1\nRadApplicationDelay=16\nRadApplicationDelay.Building=16\nRadLevelMax=500\nRadLevelDelay=90\nRadLevelFactor=.2\nRadSiteWarhead=RadSite\n\n\
[Warheads]\n0=RadSite\n1=RadSiteToxic\n2=RadSiteBlast\n3=RadSiteZero\n\n\
[RadiationTypes]\n0=ToxicField\n1=OtherField\n2=VioletField\n3=DemoPurple\n4=OwnerRad\n5=BlastRad\n6=ZeroBlast\n7=CountedField\n8=UnlimitedField\n9=ZeroLife\n10=OrderKiller\n11=OrderBlast\n12=FullBlast\n\n\
[ToxicField]\nRadLevelFactor=1.0\nRadLevelMax=250\nRadApplicationDelay=1\nRadSiteWarhead=RadSiteToxic\n\n\
[OtherField]\nRadLevelFactor=0.1\nRadLevelMax=250\n\n\
[VioletField]\nRadColor=255,0,255\nRadLightFactor=1.0\nRadTintFactor=1.0\n\n\
[DemoPurple]\nRadColor=255,0,255\nRadLightFactor=0.6\nRadTintFactor=2.0\nRadDurationMultiple=6\nRadLevelMax=400\n\n\
[OwnerRad]\nRadLevelFactor=1.0\nRadLevelMax=250\nRadHasOwner=yes\nRadHasInvoker=yes\n\n\
[BlastRad]\nRadLevelFactor=1.0\nRadLevelMax=250\nRadSiteWarhead=RadSiteBlast\nRadSiteWarhead.Detonate=yes\nRadSiteWarhead.Detonate.Full=no\n\n\
[ZeroBlast]\nRadLevelFactor=1.0\nRadLevelMax=250\nRadSiteWarhead=RadSiteZero\nRadSiteWarhead.Detonate=yes\nRadSiteWarhead.Detonate.Full=no\n\n\
[FullBlast]\nRadLevelFactor=1.0\nRadLevelMax=250\nRadSiteWarhead=RadSiteZero\nRadSiteWarhead.Detonate=yes\nRadSiteWarhead.Detonate.Full=yes\n\n\
[CountedField]\nRadLevelFactor=1.0\nRadLevelMax=250\nRadApplicationDelay=1\nRadSiteWarhead=RadSiteToxic\n\n\
[UnlimitedField]\nRadLevelFactor=1.0\nRadLevelMax=250\nRadApplicationDelay=1\nRadBuildingDamageMaxCount=-1\nRadSiteWarhead=RadSiteToxic\n\n\
[ZeroLife]\nRadDurationMultiple=0\nRadLevelFactor=1.0\nRadLevelMax=250\nRadApplicationDelay=1\nRadSiteWarhead=RadSiteToxic\n\n\
[OrderKiller]\nRadLevelFactor=2.0\nRadLevelMax=250\nRadApplicationDelay=1\nRadSiteWarhead=RadSiteToxic\n\n\
[OrderBlast]\nRadLevelFactor=0.1\nRadLevelMax=250\nRadApplicationDelay=1\nRadSiteWarhead=RadSiteBlast\nRadSiteWarhead.Detonate=yes\nRadSiteWarhead.Detonate.Full=no\n\n\
[RadSiteBlast]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nCellSpread=3\n\n\
[RadSiteZero]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nCellSpread=0\n\n\
[RadSiteToxic]\nVerses=100%,100%,100%,50%,10%,10%,0%,0%,0%,100%,100%\nInfDeath=7\nRadiation=yes\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&ini, art)
        .expect("phobos radiation rules should parse")
}

/// A bound radiation type drives the site's level clamp, its damage factor
/// and its own warhead; the default-type path on the same scene keeps the
/// globals.
#[test]
fn phobos_custom_radiation_type_damage_uses_the_bound_types_parameters() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let bound = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("bound victim spawns");
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("ToxicField"));
    rad_frame(&mut sim, &rules, 16);
    assert_eq!(
        i64::from(sim.substrate.entities.health(bound).unwrap().current()),
        50,
        "RadLevelMax=250 clamps the site level and RadLevelFactor=1.0 applies it"
    );

    let mut stock = radiation_scene(&rules);
    let default = stock
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("default victim spawns");
    irradiate(&mut stock, &rules, (5, 5), 500, 2);
    rad_frame(&mut stock, &rules, 16);
    assert_eq!(
        i64::from(stock.substrate.entities.health(default).unwrap().current()),
        200,
        "the default Radiation entry keeps the global 500 level and 0.2 factor"
    );
}

#[test]
fn phobos_independent_sites_at_one_center_damage_from_each_type() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let victim = sim
        .spawn_object("MTNK", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("ToxicField"));
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("OtherField"));
    assert_eq!(
        sim.radiation.sites_at((5, 5)).count(),
        2,
        "different RadType sites do not merge"
    );

    rad_frame(&mut sim, &rules, 16);
    assert!(
        sim.substrate.entities.health(victim).unwrap().current() < 300,
        "both type groups commit damage at the shared cell"
    );
}

#[test]
fn phobos_building_radiation_uses_its_own_delay_and_immunity() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let building = sim
        .spawn_object("RADBLDG", "Americans", 5, 5, 0, &rules)
        .expect("building spawns");
    let immune = sim
        .spawn_object("IRONBLDG", "Americans", 8, 5, 0, &rules)
        .expect("immune building spawns");
    irradiate(&mut sim, &rules, (5, 5), 500, 2);
    irradiate(&mut sim, &rules, (8, 5), 500, 2);

    rad_frame(&mut sim, &rules, 16);
    assert!(
        sim.substrate.entities.health(building).unwrap().current() < 750,
        "RadApplicationDelay.Building=16 applies on the frame boundary"
    );
    assert_eq!(
        sim.substrate.entities.health(immune).unwrap().current(),
        750,
        "ImmuneToRadiation still skips the Phobos building path"
    );
}

#[test]
fn phobos_building_damage_max_count_limits_each_site_per_pass() {
    let mut rules = phobos_radiation_rules();
    // CountedField inherits this global; UnlimitedField overrides it to -1.
    rules.radiation.building_damage_max_count = 1;
    let mut sim = radiation_scene(&rules);
    let counted = sim
        .spawn_object("WIDEBLDG", "Americans", 4, 4, 0, &rules)
        .expect("counted building spawns");
    let unlimited = sim
        .spawn_object("WIDEBLDG", "Americans", 10, 10, 0, &rules)
        .expect("unlimited building spawns");
    // Spread 2 gives the 2x2 foundation cells 250, 150, 150 and 108 levels.
    irradiate_bound(&mut sim, &rules, (4, 4), 500, 2, Some("CountedField"));
    irradiate_bound(&mut sim, &rules, (10, 10), 500, 2, Some("UnlimitedField"));

    rad_frame(&mut sim, &rules, 16);
    assert_eq!(
        sim.substrate.entities.health(counted).unwrap().current(),
        4750,
        "max count 1 commits only the first foundation-cell hit of 250"
    );
    assert_eq!(
        sim.substrate.entities.health(unlimited).unwrap().current(),
        4342,
        "max count -1 lets every foundation cell hit for 250+150+150+108"
    );

    rad_frame(&mut sim, &rules, 32);
    assert_eq!(
        sim.substrate.entities.health(counted).unwrap().current(),
        4500,
        "the limit counts hits within one building AI pass, not across passes"
    );
    assert_eq!(
        sim.substrate.entities.health(unlimited).unwrap().current(),
        3684,
        "the unlimited site keeps hitting every foundation cell on the next pass"
    );
}

#[test]
fn phobos_building_damage_max_count_counts_each_site_alone() {
    let mut rules = phobos_radiation_rules();
    rules.radiation.building_damage_max_count = 1;
    let lost = |centers: &[(u16, u16)]| {
        let mut sim = radiation_scene(&rules);
        let building = sim
            .spawn_object("WIDEBLDG", "Americans", 4, 4, 0, &rules)
            .expect("building spawns");
        for &center in centers {
            irradiate_bound(&mut sim, &rules, center, 100, 2, Some("CountedField"));
        }
        rad_frame(&mut sim, &rules, 16);
        5000 - sim.substrate.entities.health(building).unwrap().current()
    };
    let (first, second) = (lost(&[(4, 4)]), lost(&[(5, 5)]));
    assert!(first > 0 && second > 0);
    assert_eq!(
        lost(&[(4, 4), (5, 5)]),
        first + second,
        "one site's hit leaves the other site its own"
    );
}

#[test]
fn phobos_cell_sites_act_in_site_creation_order() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let victim = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    let neighbour = sim
        .spawn_object("E2", "Americans", 6, 5, 0, &rules)
        .expect("neighbour spawns");
    // Both sites are confined to the victim's cell; the later-created blast
    // would still damage the adjacent infantry with CellSpread=3 if it ran.
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 0, Some("OrderKiller"));
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 0, Some("OrderBlast"));

    rad_frame(&mut sim, &rules, 16);
    assert!(!sim.substrate.entities.is_object_alive(victim));
    assert_eq!(
        sim.substrate.entities.health(neighbour).unwrap().current(),
        300,
        "the creation-order first group kills the target before the later blast group"
    );
}

#[test]
fn phobos_remerged_zero_level_site_keeps_creation_order_in_damage() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let terrain = sim.map.resolved_terrain.clone();
    let center = (5, 5);
    irradiate_bound(&mut sim, &rules, center, 150, 0, Some("OrderKiller"));
    irradiate_bound(&mut sim, &rules, center, 250, 0, Some("OrderBlast"));
    let killer_id = sim
        .radiation
        .site_at(center)
        .expect("killer site exists")
        .id();
    let blast_id = sim
        .radiation
        .sites_at(center)
        .map(|site| site.id())
        .find(|id| *id != killer_id)
        .expect("blast site exists");

    // At frame 90 OrderKiller's remaining lifetime yields zero level steps
    // left, clearing its cell slot while its site still lives for ten frames.
    let mut deltas = Vec::new();
    for frame in 1..=90 {
        sim.radiation
            .tick_decay(frame, &rules, terrain.as_ref(), &mut deltas);
    }
    assert_eq!(
        sim.radiation.cell_site_levels(center).collect::<Vec<_>>(),
        vec![(blast_id, 125)],
        "the zero-level killer slot leaves the cell"
    );
    assert!(sim.radiation.site(killer_id).is_some());

    irradiate_bound_at(&mut sim, &rules, center, 100, 0, Some("OrderKiller"), 90);
    assert_eq!(
        sim.radiation.cell_site_levels(center).collect::<Vec<_>>(),
        vec![(killer_id, 160), (blast_id, 125)],
        "the merged site returns before the later-created type group"
    );

    let victim = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    let neighbour = sim
        .spawn_object("E2", "Americans", 6, 5, 0, &rules)
        .expect("neighbour spawns");
    rad_frame(&mut sim, &rules, 96);
    assert!(!sim.substrate.entities.is_object_alive(victim));
    assert_eq!(
        sim.substrate.entities.health(neighbour).unwrap().current(),
        300,
        "the restored first group kills the target before the blast group"
    );
}

#[test]
fn phobos_zero_lifetime_type_stays_safe_without_black_light_or_decay_division() {
    let rules = phobos_radiation_rules();
    let mut radiation = crate::sim::radiation::RadiationState::default();
    let mut light_deltas = Vec::new();
    radiation.apply_detonation(
        crate::sim::radiation::RadDetonation {
            rx: 5,
            ry: 5,
            rad_level: 500,
            spread: 2,
            rad_type: Some("ZeroLife".to_owned()),
            firing_house: None,
            invoker: None,
        },
        0,
        "TEMPERATE",
        &rules,
        None,
        &mut light_deltas,
    );
    let site = radiation
        .site_at((5, 5))
        .expect("zero lifetime site exists");
    assert_eq!(site.duration(), 0);
    assert_eq!(site.level_steps(), 0);
    assert!(
        site.light_source().is_none(),
        "a zero lifetime publishes no black light source"
    );
    radiation.decay_step(site.id(), None, true, 90);
    assert_eq!(
        radiation.cell_level((5, 5)),
        0.0,
        "zero level steps clear the cell instead of dividing by zero"
    );
    let mut removal_deltas = Vec::new();
    radiation.tick_decay(1, &rules, None, &mut removal_deltas);
    assert!(radiation.is_empty());
    assert!(
        removal_deltas
            .iter()
            .any(|delta| delta.center == (5, 5) && delta.source.is_none()),
        "the malformed site still retires with a light removal"
    );
}

#[test]
fn phobos_type_application_delay_replaces_the_shared_foot_gate() {
    let mut rules = phobos_radiation_rules();
    rules.radiation.use_global_rad_application_delay = false;
    let mut sim = radiation_scene(&rules);
    let victim = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("ToxicField"));

    // The global gate is 16; this bound type asks for every frame.
    rad_frame(&mut sim, &rules, 5);
    assert_eq!(
        i64::from(sim.substrate.entities.health(victim).unwrap().current()),
        50,
        "ToxicField RadApplicationDelay=1 admits frame 5"
    );
}

/// A dog keeps its object while it plays its death. The original lets it take
/// its step in the frame radiation kills it (`0x004DA62F`); Phobos ends its
/// Foot AI there (hook `0x004DA59F`), so it steps again from the next frame,
/// also when a later dose hurts the dying dog. One that lives through the doses
/// takes every step.
#[test]
fn a_dog_killed_by_radiation_skips_its_step_with_phobos() {
    use DogOutcome::*;
    for split in [false, true] {
        for phobos in [false, true] {
            check_dog_radiation_step(phobos, split, 300, &[], Survives);
        }
        check_dog_radiation_step(false, split, 1, &[], DiesMoving);
        check_dog_radiation_step(true, split, 1, &[], DiesStill);
    }
}

/// Direct damage stops a newly killed dog. A blast checks whether the
/// object is still active, even when another field hit it first.
#[test]
fn only_a_lethal_direct_hit_stops_a_dog_in_overlapping_fields() {
    use DogOutcome::*;
    for split in [false, true] {
        for blast in ["ZeroBlast", "FullBlast"] {
            check_dog_radiation_step(true, split, 300, &[blast, "ToxicField"], DiesStill);
            check_dog_radiation_step(true, split, 300, &["ToxicField", blast], DiesMoving);
            check_dog_radiation_step(true, split, 1, &[blast, "ToxicField"], DiesMoving);
        }
    }
}

enum DogOutcome {
    Survives,
    DiesMoving,
    DiesStill,
}

fn dog_rules(custom_fields: bool) -> RuleSet {
    let art = IniFile::from_str(
        "[E2]\nSequence=DogSequence\n[DogSequence]\nReady=0,1,1\nWalk=8,6,6\n\
         Die1=56,90,0\nDie2=56,90,0\n",
    );
    let mut rules = if custom_fields {
        phobos_radiation_rules_with_art(&art)
    } else {
        radiation_rules_with_art(&art)
    };
    let dog = rules.object_mut_for_test("E2").unwrap();
    dog.not_human = true;
    dog.speed = 1;
    dog.locomotor = crate::rules::locomotor_type::LocomotorKind::Walk;
    rules
}

#[test]
fn a_lethal_direct_dose_stops_later_blasts_while_the_dog_plays_its_death() {
    let mut rules = dog_rules(true);
    rules.set_phobos_for_test(true);
    let mut sim = radiation_scene(&rules);
    let dog = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .unwrap();
    let neighbour = sim
        .spawn_object("E2", "Americans", 6, 5, 0, &rules)
        .unwrap();
    // Only the blast could reach the adjacent dog.
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 0, Some("OrderKiller"));
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 0, Some("OrderBlast"));
    rad_frame(&mut sim, &rules, 16);
    assert!(!sim.substrate.entities.is_alive(dog));
    assert!(sim.substrate.entities.is_object_alive(dog));
    assert_eq!(
        sim.substrate.entities.health(neighbour).unwrap().current(),
        300
    );
}

/// Phobos (hook `0x004D7431`) answers a lethal hit on a unit that was already
/// sinking, or falling with no Magnetron holding it, as one on a dead unit: its
/// turn goes on, and so do the other fields of its cell. They do not kill it a
/// second time (hook `0x005F53AA`).
#[test]
fn a_lethal_direct_dose_ends_no_turn_of_a_falling_or_sinking_unit() {
    for crashing in [false, true] {
        for lifted in [false, true] {
            for sinking in [false, true] {
                let mut rules = dog_rules(true);
                rules.set_phobos_for_test(true);
                let mut sim = radiation_scene(&rules);
                let mut spawn = |x| {
                    sim.spawn_object("E2", "Americans", x, 5, 0, &rules)
                        .unwrap()
                };
                let (dog, neighbour) = (spawn(5), spawn(6));
                {
                    let unit = sim.substrate.entities.get_mut(dog).unwrap();
                    unit.crash.set_crashing_for_test(crashing);
                    unit.lift_mut().set_swap_active_for_test(lifted);
                }
                let mut sinking_state =
                    crate::sim::world::sinking_state::SinkingState::AFLOAT;
                sinking_state.set_active_for_test(sinking);
                sim.substrate.entities
                    .set_sinking_for_test(dog, sinking_state);
                // Only the blast could reach the adjacent dog.
                for field in ["OrderKiller", "ToxicField", "OrderBlast"] {
                    irradiate_bound(&mut sim, &rules, (5, 5), 500, 0, Some(field));
                }

                sim.session.set_binary_frame_for_test(16);
                let dose = world_receiver::foot_radiation_dose(
                    &sim.receiver_fixture,
                    &sim.substrate,
                    &mut sim.interner,
                    &sim.terrain_objects,
                    sim.map.resolved_terrain.as_ref(),
                    &sim.radiation,
                    16,
                    &rules,
                    dog,
                )
                .expect("the field reaches it");
                let mut direct_hits = 0;
                let ended = world_receiver::apply_radiation(
                    &mut sim,
                    &rules,
                    dog,
                    dose,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                    |_| direct_hits += 1,
                );

                let case = format!("crashing {crashing}, lifted {lifted}, sinking {sinking}");
                assert!(!sim.substrate.entities.is_alive(dog), "{case}");
                assert!(sim.substrate.entities.is_object_alive(dog), "{case}");
                let goes_on = sinking || (crashing && !lifted);
                assert_eq!(ended, !goes_on, "{case}");
                assert_eq!(direct_hits, 1, "{case}: it dies once");
                let hurt = sim.substrate.entities.health(neighbour).unwrap().current() < 300;
                assert_eq!(hurt, goes_on, "{case}");
            }
        }
    }
}

fn check_dog_radiation_step(
    phobos: bool,
    split: bool,
    strength: i32,
    fields: &[&str],
    expected: DogOutcome,
) {
    let mut rules = dog_rules(!fields.is_empty());
    rules.set_phobos_for_test(phobos);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
    sim.separate_turn_streams(split);
    let dog = sim
        .spawn_object("E2", "Americans", 16, 16, 0, &rules)
        .expect("dog spawns");
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Move {
            entity_id: dog,
            target_rx: 24,
            target_ry: 16,
        },
        Some(&rules),
    ));
    let grid = crate::sim::pathfinding::PathGrid::new(32, 32);
    let frame = |sim: &mut crate::sim::world::Simulation, frame| {
        sim.session.set_binary_frame_for_test(frame);
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    };
    (1..16).for_each(|now| frame(&mut sim, now));
    if fields.is_empty() {
        irradiate(&mut sim, &rules, (16, 16), 500, 6);
    } else {
        for field in fields {
            irradiate_bound(&mut sim, &rules, (16, 16), 500, 6, Some(field));
        }
    }
    let health = sim.substrate.entities.health_mut_for_test(dog).unwrap();
    health.set_for_test(strength);
    let place = |sim: &crate::sim::world::Simulation| {
        let entity = sim
            .substrate
            .entities
            .get(dog)
            .expect("still playing its death");
        crate::sim::movement::ground_pose::position_world_xy(&entity.position)
    };

    for (dose, next) in [(16, 17), (32, 33)] {
        let before = place(&sim);
        frame(&mut sim, dose);
        let left = sim.substrate.entities.health(dog).unwrap().current();
        assert!(left < strength, "the dose hurts it");
        assert_eq!(left == 0, !matches!(expected, DogOutcome::Survives));
        let hit = place(&sim);
        let case = format!("phobos {phobos}, split {split}, {strength}, frame {dose}, {fields:?}");
        let held = matches!(expected, DogOutcome::DiesStill) && dose == 16;
        assert_eq!(hit == before, held, "{case}: {before:?} {hit:?}");
        frame(&mut sim, next);
        assert_ne!(place(&sim), hit, "{case}: the step goes on");
        (next + 1..32).for_each(|now| frame(&mut sim, now));
    }
}

#[test]
fn phobos_zero_building_delay_keeps_buildings_immune() {
    let mut rules = phobos_radiation_rules();
    rules.radiation.application_delay_building = 0;
    let mut sim = radiation_scene(&rules);
    let building = sim
        .spawn_object("RADBLDG", "Americans", 5, 5, 0, &rules)
        .expect("building spawns");
    irradiate(&mut sim, &rules, (5, 5), 500, 2);

    rad_frame(&mut sim, &rules, 16);
    assert_eq!(
        sim.substrate.entities.health(building).unwrap().current(),
        750,
        "RadApplicationDelay.Building=0 leaves the building untouched"
    );
}

#[test]
fn phobos_radiation_skips_temporally_targeted_foot() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let victim = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(victim)
        .unwrap();
    entity.set_temporal_for_test(
        status,
        crate::sim::temporal::TemporalState::warped_by_for_test(99),
    );
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("ToxicField"));

    rad_frame(&mut sim, &rules, 16);
    assert_eq!(
        i64::from(sim.substrate.entities.health(victim).unwrap().current()),
        300,
        "TemporalTargetingMe skips the Foot radiation block"
    );
}

#[test]
fn phobos_building_radiation_skips_temporally_targeted_structures() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let building = sim
        .spawn_object("RADBLDG", "Americans", 5, 5, 0, &rules)
        .expect("building spawns");
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(building)
        .unwrap();
    entity.set_temporal_for_test(
        status,
        crate::sim::temporal::TemporalState::warped_by_for_test(99),
    );
    irradiate(&mut sim, &rules, (5, 5), 500, 2);

    rad_frame(&mut sim, &rules, 16);
    assert_eq!(
        sim.substrate.entities.health(building).unwrap().current(),
        750,
        "TemporalTargetingMe skips the Phobos building radiation branch"
    );
}

#[test]
fn phobos_detonate_warhead_no_full_still_applies_area_damage() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let victim = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("BlastRad"));

    rad_frame(&mut sim, &rules, 16);
    assert_eq!(
        i64::from(sim.substrate.entities.health(victim).unwrap().current()),
        50,
        "Detonate=yes / Full=no commits the bare 250-point area call"
    );
}

#[test]
fn phobos_detonate_warhead_with_zero_cell_spread_still_hits_the_target() {
    let rules = phobos_radiation_rules();
    let mut sim = radiation_scene(&rules);
    let victim = sim
        .spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("ZeroBlast"));

    rad_frame(&mut sim, &rules, 16);
    assert_eq!(
        i64::from(sim.substrate.entities.health(victim).unwrap().current()),
        50,
        "DamageAreaWithTarget keeps the intended target when CellSpread=0"
    );
}

/// A Desolator deployed at (10, 10).
fn deployed_desolator(phobos: bool, ares: bool) -> (crate::sim::world::Simulation, RuleSet, u64) {
    let art = IniFile::from_str(
        "[DESO]\nSequence=DesoFixture\n[DesoFixture]\nDeployed=100,1,0\nDeployedFire=100,3,0\n",
    );
    let _way = crate::rules::ares_switch::read_ares_way(ares);
    let mut rules = radiation_rules_with_art(&art);
    assert_eq!(rules.ares(), ares);
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules.set_phobos_for_test(phobos);
    let mut sim = crate::sim::world::Simulation::new();
    // Infantry AreaFire compares actual Cell identities. Supply the map that
    // owns both the firer's ObjectGetCell result and its self-target Cell.
    // The firer's ordinary Infantry Unlimbo also reads Clear/Foot admission.
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        16,
    ));
    let deso = sim
        .spawn_object("DESO", "Americans", 10, 10, 0, &rules)
        .expect("desolator spawns");
    sim.substrate
        .entities
        .get_mut(deso)
        .unwrap()
        .mission_leaf
        .set_infantry_doing_verified(28)
        .unwrap();
    (sim, rules, deso)
}

/// Supplies a due Guard dispatch of `deso` directly, and returns its shots.
/// FireAt belongs to that native mission, not a late global target
/// synthesizer. Its new Bullet takes the ordinary tail.
fn deployed_guard_visit(
    sim: &mut crate::sim::world::Simulation,
    rules: &RuleSet,
    deso: u64,
    frame: u32,
) -> Vec<crate::sim::world::SimFireEvent> {
    sim.session.set_binary_frame_for_test(frame);
    let mission = sim.substrate.entities.mission_mut_for_test(deso).unwrap();
    mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Guard),
        suspended: mission.suspended(),
        queued: MissionId::NONE,
        movement_bypass_latch: mission.movement_bypass_latch(),
        handler_state: mission.handler_state(),
        mission_start_frame: mission.mission_start_frame(),
        ai_counter: mission.ai_counter(),
        dispatch_timer: MissionDispatchTimer::at_frame(frame),
    });
    sim.fire_events.clear_for_test();
    let first_tail = sim.next_stable_object_id();
    sim.object_ai_visit_one(
        deso,
        Some(rules),
        &mut crate::sim::world::ObjectAiCtx::default(),
    );
    sim.visit_combat_tail(
        first_tail,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    sim.fire_events.to_vec()
}

/// Deploys a Desolator, lets its field fade below a third of `RadLevel` (with
/// Phobos on, out completely), and returns the field's level after the shot
/// that follows.
fn deployed_desolator_refire_level(phobos: bool, ares: bool) -> i32 {
    let (mut sim, rules, deso) = deployed_desolator(phobos, ares);
    let guard_visit = |sim: &mut crate::sim::world::Simulation, frame| {
        deployed_guard_visit(sim, &rules, deso, frame)
    };

    // Tick 1: gate open (no site) → self-targeted deploy-weapon shot.
    let events = guard_visit(&mut sim, 1);
    assert_eq!(events.len(), 1, "deployed self-irradiate fires");
    assert_eq!(
        sim.interner.resolve(events[0].weapon_id),
        "RadEruptionWeapon"
    );
    assert_eq!(events[0].target, TargetKind::Cell(10, 10));
    let site = sim
        .radiation
        .site_at((10, 10))
        .expect("detonation armed a site at the desolator's cell");
    assert_eq!(site.level(), 500);
    assert_eq!(sim.radiation.cell_level((10, 10)), 500.0);

    // Tick 2: gate closed (effective 500 ≥ 500/3) → no fire, self-target
    // cleared.
    let events = guard_visit(&mut sim, 2);
    assert_eq!(events.len(), 0, "gate closed after re-arm");
    assert!(
        sim.substrate.entities.attack_target_of(deso).is_none(),
        "synthesized self-target is cleared once the gate closes"
    );

    // Decay the site below RadLevel/3 (= 166): effective = remaining×500/500
    // drops below 166 once remaining < 167.
    for frame in 3..=340 {
        let mut light_deltas = Vec::new();
        sim.radiation
            .tick_decay(frame, &rules, None, &mut light_deltas);
        sim.lighting_sources.apply_radiation_deltas(light_deltas);
    }
    let site = sim.radiation.site_at((10, 10)).expect("site still alive");
    assert!(crate::sim::radiation::RadiationState::current_site_level(site) < 500 / 3);

    // Below a third the original's gate reopens. Phobos's stays closed for as
    // long as any level is left.
    if phobos {
        assert_eq!(guard_visit(&mut sim, 341).len(), 0, "closed below a third");
        let mut deltas = Vec::new();
        for frame in 342..=499 {
            sim.radiation.tick_decay(frame, &rules, None, &mut deltas);
        }
        let site = sim.radiation.site_at((10, 10)).expect("site still alive");
        let left = crate::sim::radiation::RadiationState::current_site_level(site);
        assert!((1..10).contains(&left), "{left}");
        assert_eq!(
            guard_visit(&mut sim, 500).len(),
            0,
            "closed at level {left}"
        );
        for frame in 501..=600 {
            sim.radiation.tick_decay(frame, &rules, None, &mut deltas);
        }
        assert!(
            sim.radiation.site_at((10, 10)).is_none(),
            "the field is gone"
        );
    }
    let events = guard_visit(&mut sim, 601);
    assert_eq!(events.len(), 1, "the gate reopens");
    let site = sim.radiation.site_at((10, 10)).expect("merged site");
    assert_eq!(sim.radiation.sites_at((10, 10)).count(), 1);
    site.level()
}

#[test]
fn deployed_desolator_self_irradiates_and_refires_below_third() {
    for ares in [false, true] {
        assert!(
            deployed_desolator_refire_level(false, ares) > 500,
            "re-detonation merged effective + added (Ares {ares})"
        );
    }
}

#[test]
fn deployed_desolator_under_phobos_refires_once_its_field_is_gone() {
    for ares in [false, true] {
        assert_eq!(
            deployed_desolator_refire_level(true, ares),
            500,
            "a new field at the weapon's full level (Ares {ares})"
        );
    }
}

/// Only with Phobos and Ares does any level at all hold the shot back. With
/// Phobos alone the level a field started with is compared with a third of the
/// weapon's (166), without Phobos what is left of it.
#[test]
fn a_field_holds_a_deployed_desolator_back_by_the_rule_of_each_switch() {
    for (phobos, ares, weak, faded) in [
        (false, false, 1, 1),
        (false, true, 1, 1),
        (true, false, 1, 0),
        (true, true, 0, 0),
    ] {
        for (rad_level, frames, shots) in [(100, 1, weak), (500, 400, faded)] {
            let (mut sim, rules, deso) = deployed_desolator(phobos, ares);
            irradiate(&mut sim, &rules, (10, 10), rad_level, 10);
            for frame in 1..=frames {
                sim.radiation
                    .tick_decay(frame, &rules, None, &mut Vec::new());
            }
            let site = sim.radiation.site_at((10, 10)).expect("the field is there");
            let left = crate::sim::radiation::RadiationState::current_site_level(site);
            assert!((99..=100).contains(&left), "{left}");
            assert_eq!(
                deployed_guard_visit(&mut sim, &rules, deso, frames + 1).len(),
                shots,
                "Phobos {phobos}, Ares {ares}, a field of {rad_level}"
            );
        }
    }
}

#[test]
fn deployed_desolator_ground_force_fire_follows_fix_original_bugs() {
    use crate::sim::command::{Command, CommandSender};

    let art = IniFile::from_str(
        "[DESO]\nSequence=DesoFixture\n[DesoFixture]\nDeployed=100,1,0\nDeployedFire=100,3,0\n",
    );
    // Native InfantryClass::GetFireError I8 (`0x0051CB08`): AreaFire=yes
    // fires only at the infantry's own cell, so the force-fired ground cell
    // must be the cell the deployed Desolator stands on.
    let target = (10, 10);
    for fixed in [false, true] {
        let mut rules = radiation_rules_with_art(&art);
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules.general.fix_original_bugs = fixed;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0);
        sim.set_input_delay_ticks(0);
        let deso = sim
            .spawn_object("DESO", "Americans", 10, 10, 0, &rules)
            .expect("desolator spawns");
        sim.substrate
            .entities
            .get_mut(deso)
            .unwrap()
            .mission_leaf
            .set_infantry_doing_verified(28)
            .unwrap();
        sim.session.set_binary_frame_for_test(0);
        let force = Command::ForceAttackCell {
            attacker_id: deso,
            target_rx: target.0,
            target_ry: target.1,
        };
        sim.apply_command_with_overlays(
            CommandSender::HouseOrder,
            "Americans",
            &force,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("force-fire order admitted");

        let mut max_level = 0;
        let mut max_remaining = 0;
        let mut shots = 0;
        let mut previous_remaining = None;
        for frame in 1..=360u32 {
            sim.session.set_binary_frame_for_test(frame);
            assert!(
                sim.advance_tick(&[], Some(&rules), None, None, 100)
                    .frame_committed
            );
            if let Some(site) = sim.radiation.site_at(target) {
                if previous_remaining.is_none_or(|remaining| site.remaining() > remaining) {
                    shots += 1;
                }
                previous_remaining = Some(site.remaining());
                max_level = max_level.max(site.level());
                max_remaining = max_remaining.max(site.remaining());
            }
        }
        assert!(
            shots >= 3,
            "fix={fixed}: the ground target was fired on repeatedly ({shots})"
        );
        if fixed {
            assert_eq!(max_level, 500, "the fixed site stays at RadLevelMax");
            assert_eq!(
                max_remaining, 500,
                "each refresh lasts only RadLevelMax frames"
            );
        } else {
            assert!(
                max_level > 500 && max_remaining > 500,
                "stock merge stacks the force-fired site ({max_level}/{max_remaining})"
            );
        }

        // Withdraw the Desolator so its Guard self-irradiation cannot keep
        // refreshing the field. The fixed 500-level site then expires after
        // 500 frames; stock's stacked site outlives the same span.
        sim.despawn_entity_for_test(deso);
        for frame in 361..=860u32 {
            sim.session.set_binary_frame_for_test(frame);
            assert!(
                sim.advance_tick(&[], Some(&rules), None, None, 100)
                    .frame_committed
            );
        }
        assert_eq!(
            sim.radiation.site_at(target).is_none(),
            fixed,
            "fix={fixed}: only the fixed field ends within 500 frames after the Desolator leaves"
        );
    }
}

/// A field from a save written before the Phobos radiation types keeps
/// hurting and fading when a game with the Phobos switch on loads it: the
/// load moves it into the per-site levels the Phobos damage and decay read.
/// An ordinary player load restarts the level clocks; a custom session's
/// load keeps its continuation instead.
#[test]
fn a_phobos_load_keeps_a_stock_field_hurting_and_fading() {
    use crate::rules::rule_policy::AllowWinTagsPolicy;

    let stock_rules = radiation_rules();
    let rules = phobos_radiation_rules();
    for custom_session in [false, true] {
        let mut old = radiation_scene(&stock_rules);
        if custom_session {
            let stock = old.session.rule_policy();
            let mut policy = stock.with_allow_win_tags(AllowWinTagsPolicy::RequireClear);
            if policy == stock {
                policy = stock.with_allow_win_tags(AllowWinTagsPolicy::Ignore);
            }
            old.install_session_admission(
                old.session.game_mode(),
                old.session.multiplayer_mode_class(),
                policy,
            );
        }
        assert_eq!(old.retains_snapshot_continuation(), custom_session);
        let victim = old
            .spawn_object("MTNK", "Americans", 5, 5, 0, &stock_rules)
            .expect("victim spawns");
        irradiate(&mut old, &stock_rules, (5, 5), 500, 2);
        assert!(old.radiation.sites().all(|site| site.rad_type().is_none()));
        let terrain = old.map.resolved_terrain.as_ref().expect("terrain").clone();
        *old.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(
            terrain.width(),
            terrain.height(),
        ));
        let bytes = crate::sim::snapshot::GameSnapshot::save(&old, 0, 0, "stock field", 0);

        let (mut sim, _) = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("the save loads")
            .restore_player_world(
                crate::sim::world::SnapshotProcessState::Live(&old),
                &rules,
                terrain,
                Default::default(),
                crate::sim::snapshot::PlayerSaveCells::FixtureBaseline,
            )
            .expect("the player world restores");
        let site = sim.radiation.site_at((5, 5)).expect("the field survives");
        assert_eq!(site.rad_type(), Some("Radiation"));
        assert_eq!(
            sim.radiation.cell_site_levels((5, 5)).collect::<Vec<_>>(),
            [(site.id(), 500)],
            "custom session: {custom_session}"
        );

        let mut levels = Vec::new();
        for frame in 1..=500u32 {
            rad_frame(&mut sim, &rules, frame);
            if frame == 16 {
                let health = sim
                    .substrate
                    .entities
                    .health(victim)
                    .map(|health| i64::from(health.current()));
                assert_eq!(
                    health,
                    Some(200),
                    "custom session {custom_session}: the first application hurts, \
                     level 500 x RadLevelFactor 0.2 through RadSite"
                );
            }
            if [2, 92, 182, 272, 362, 452].contains(&frame) {
                levels.push(sim.radiation.cell_level((5, 5)));
            }
        }
        assert_eq!(
            levels,
            [500.0, 400.0, 300.0, 200.0, 100.0, 0.0],
            "custom session {custom_session}: one level step per RadLevelDelay"
        );
        assert_eq!(
            sim.radiation.sites().count(),
            0,
            "custom session {custom_session}: the field expires on time"
        );
    }
}

// ---------------------------------------------------------------------------
// Phobos WarheadTypeExt::DetonateAt -> BulletExt::Detonate tail through a
// RadSiteWarhead.Detonate.Full radiation site.
// ---------------------------------------------------------------------------

fn phobos_radiation_tail_rules(extra_warhead_keys: &str) -> RuleSet {
    phobos_radiation_tail_rules_with_art(
        extra_warhead_keys,
        "[A]\nRate=100000\n[B]\nRate=100000\n[C]\nRate=100000\n[D]\nRate=100000\n",
    )
}

fn phobos_radiation_tail_rules_with_art(extra_warhead_keys: &str, art_text: &str) -> RuleSet {
    phobos_radiation_tail_rules_with_art_and_factor(extra_warhead_keys, art_text, "1.0")
}

fn phobos_radiation_tail_rules_with_art_and_factor(
    extra_warhead_keys: &str,
    art_text: &str,
    rad_level_factor: &str,
) -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "\
[General]\nPhobos=yes\n\n\
[InfantryTypes]\n0=E2\n\n\
[VehicleTypes]\n0=DEST\n\n\
[E2]\nStrength=2000\nArmor=none\nSpeed=4\n\n\
[DEST]\nStrength=300\nArmor=heavy\nSpeed=6\nSpeedType=Float\nNaval=yes\n\n\
[Warheads]\n0=RadSite\n1=BlastWH\n\n\
[RadSite]\nVerses=100%,100%,100%,50%,10%,10%,0%,0%,0%,100%,100%\nRadiation=yes\n\n\
[BlastWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
CellSpread=2\nPercentAtMax=1\nConventional=yes\nAnimList=A,B\nAnimList.CreateAll=yes\n\
SplashList=C,D\nSplashList.CreateAll=yes\n{extra_warhead_keys}\n\n\
[Radiation]\nRadDurationMultiple=1\nRadApplicationDelay=16\nRadLevelMax=500\n\
RadLevelDelay=90\nRadLevelFactor=.2\nRadSiteWarhead=RadSite\n\n\
[RadiationTypes]\n0=BlastFull\n\n\
[BlastFull]\nRadLevelFactor={rad_level_factor}\nRadLevelMax=250\nRadSiteWarhead=BlastWH\n\
RadSiteWarhead.Detonate=yes\nRadSiteWarhead.Detonate.Full=yes\nRadHasOwner=yes\n\n\
[Animations]\n0=A\n1=B\n2=C\n3=D\n"
    ));
    let art = IniFile::from_str(art_text);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
        .expect("radiation tail rules should parse");
    let mut art_registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    for name in ["A", "B", "C", "D"] {
        art_registry.bind_anim_frame_count_for_test(name, 1);
    }
    rules.install_art_data(art_registry);
    rules
}

fn anim_names(sim: &crate::sim::world::Simulation) -> Vec<String> {
    let mut names: Vec<String> = sim
        .anims()
        .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn phobos_radiation_full_detonation_runs_the_phobos_animation_tail() {
    let rules = phobos_radiation_tail_rules(
        "AnimList.CreationInterval=2\nAnimList.ScatterMin=1\nAnimList.ScatterMax=1\n",
    );
    let mut sim = radiation_scene(&rules);
    sim.spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("BlastFull"));
    let rng_before = sim.scenario_rng.native_state_hex();
    rad_frame(&mut sim, &rules, 16);
    assert_eq!(
        anim_names(&sim),
        ["A", "B"],
        "CreateAll runs in the radiation detonation's Phobos bullet tail"
    );
    let positions: Vec<_> = sim
        .anims()
        .map(|(_, anim)| (anim.world_coord().x, anim.world_coord().y))
        .collect();
    assert_eq!(positions.len(), 2);
    assert_ne!(
        sim.scenario_rng.native_state_hex(),
        rng_before,
        "AnimList.ScatterMin/Max draws scatter RNG through the radiation tail"
    );
    rad_frame(&mut sim, &rules, 32);
    assert_eq!(
        anim_names(&sim),
        ["A", "B"],
        "AnimList.CreationInterval gates the next radiation detonation"
    );
    rad_frame(&mut sim, &rules, 48);
    assert_eq!(
        anim_names(&sim),
        ["A", "B"],
        "the second skipped detonation decrements the interval without creating"
    );
}

#[test]
fn phobos_radiation_full_detonation_selects_splash_list_and_ignores_units() {
    for (ignore, expected) in [(false, ["A", "B"]), (true, ["C", "D"])] {
        let key = if ignore {
            "Conventional.IgnoreUnits=yes\n"
        } else {
            "Conventional.IgnoreUnits=no\n"
        };
        let rules = phobos_radiation_tail_rules(key);
        let mut sim = radiation_scene(&rules);
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .expect("terrain")
            .cell_mut_for_test(5, 5)
            .expect("cell");
        cell.land_type = 2;
        cell.speed_costs.float = Some(crate::util::native_x87::NativeF32Bits::ONE);
        cell.base_speed_costs.float = Some(crate::util::native_x87::NativeF32Bits::ONE);
        sim.spawn_object("DEST", "Americans", 5, 5, 0, &rules)
            .expect("victim ship spawns");
        irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("BlastFull"));
        rad_frame(&mut sim, &rules, 16);
        assert_eq!(
            anim_names(&sim),
            expected,
            "Conventional.IgnoreUnits={ignore} on a water cell picks the matching list"
        );
    }
}

#[test]
fn phobos_radiation_full_detonation_passes_invoker_and_victim_houses() {
    let art = "\
[A]\nRate=100000\nMakeInfantry=0\nMakeInfantryOwner=Victim\n\
[B]\nRate=100000\nMakeInfantry=0\nMakeInfantryOwner=Invoker\n\
[C]\nRate=100000\n[D]\nRate=100000\n";
    let rules = phobos_radiation_tail_rules_with_art("", art);
    let mut sim = radiation_scene(&rules);
    sim.spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    let firing_house = sim.interner.intern("Russians");
    let victim_house = sim.interner.intern("Americans");
    let mut light_deltas = Vec::new();
    sim.radiation.apply_detonation(
        crate::sim::radiation::RadDetonation {
            rx: 5,
            ry: 5,
            rad_level: 500,
            spread: 2,
            rad_type: Some("BlastFull".to_owned()),
            firing_house: Some(firing_house),
            invoker: None,
        },
        0,
        sim.session.theater(),
        &rules,
        sim.map.resolved_terrain.as_ref(),
        &mut light_deltas,
    );
    sim.lighting_sources.apply_radiation_deltas(light_deltas);
    rad_frame(&mut sim, &rules, 16);
    let mut owners: Vec<_> = sim
        .anims()
        .map(|(_, anim)| {
            (
                sim.interner.resolve(anim.type_id()).to_owned(),
                anim.owner_house(),
            )
        })
        .collect();
    owners.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        owners,
        vec![
            ("A".to_owned(), Some(victim_house)),
            ("B".to_owned(), Some(firing_house)),
        ],
        "the full radiation detonation passes the victim and the firing House"
    );
}

#[test]
fn phobos_radiation_zero_damage_full_detonation_anim_z_adjust_zero_sets_anim_object() {
    let art = "\
[A]\nRate=100000\nZAdjust=7\n\
[B]\nRate=100000\nZAdjust=9\n\
[C]\nRate=100000\nZAdjust=11\n\
[D]\nRate=100000\nZAdjust=13\n";
    let rules = phobos_radiation_tail_rules_with_art_and_factor(
        "AnimZAdjust=0\nCreateAnimsOnZeroDamage=yes\n",
        art,
        "0.0",
    );
    let mut sim = radiation_scene(&rules);
    sim.spawn_object("E2", "Americans", 5, 5, 0, &rules)
        .expect("victim spawns");
    irradiate_bound(&mut sim, &rules, (5, 5), 500, 2, Some("BlastFull"));
    rad_frame(&mut sim, &rules, 16);
    let mut anims: Vec<(String, i32)> = sim
        .anims()
        .map(|(_, anim)| {
            (
                sim.interner.resolve(anim.type_id()).to_owned(),
                anim.z_adjust(),
            )
        })
        .collect();
    anims.sort();
    assert_eq!(
        anims,
        vec![("A".to_owned(), 7), ("B".to_owned(), 9)],
        "AnimZAdjust=0 on a zero-damage full RadSite detonation reaches the AnimObject as the art ZAdjust"
    );
}

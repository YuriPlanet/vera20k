//! The commander's answers to enemy aircraft and to its own lost
//! aircraft: the anti-aircraft defense it wants (`AirDefense=`) and the
//! aircraft its airfields stop building (`AirLessons=`).
use super::*;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::house_state::HouseDifficulty;

/// A construction yard, an airfield and a power plant; a flak cannon and a
/// dearer missile site that hit aircraft, a cheaper pillbox that does not;
/// a lab that draws much power; a jet that reloads at the airfield; the
/// enemy's Kirov-like bomber, rocketeers (jumpjets) and a Carrier's
/// Hornets (50 each, three for its 2000).
const RULES: &str = "\
[Countries]
0=Americans
1=Russians
[Americans]
Side=GDI
[Russians]
Side=Nod
[BuildingTypes]
0=NACNST
1=AIRF
2=NAFLAK
3=NASAM
4=PILL
5=POWR
6=LAB
[InfantryTypes]
0=ROCK
[VehicleTypes]
0=CARRIER
[AircraftTypes]
0=JET
1=ZEP
2=HORNET
[Warheads]
0=AP
1=FlakWH
[NACNST]
Strength=1000
Cost=2500
Owner=Americans,Russians
ConstructionYard=yes
Factory=BuildingType
TechLevel=1
[AIRF]
Strength=1000
Cost=1000
Owner=Americans,Russians
Prerequisite=NACNST
Factory=AircraftType
NumberOfDocks=4
AIBuildThis=yes
TechLevel=1
[NAFLAK]
Strength=900
Cost=1000
Power=-50
Owner=Americans,Russians
Prerequisite=NACNST
IsBaseDefense=yes
Primary=FlakGun
TechLevel=1
[NASAM]
Strength=900
Cost=1500
Power=-50
Owner=Americans,Russians
Prerequisite=NACNST
IsBaseDefense=yes
Primary=FlakGun
TechLevel=1
[PILL]
Strength=900
Cost=500
Owner=Americans,Russians
Prerequisite=NACNST
IsBaseDefense=yes
Primary=Gun
TechLevel=1
[POWR]
Strength=750
Cost=800
Power=200
Owner=Americans,Russians
TechLevel=1
[LAB]
Strength=1000
Cost=2000
Power=-180
Owner=Americans,Russians
TechLevel=1
[ROCK]
Strength=125
Cost=600
JumpJet=yes
Owner=Americans,Russians
Primary=Gun
TechLevel=1
[CARRIER]
Strength=800
Cost=2000
Owner=Americans,Russians
Spawns=HORNET
SpawnsNumber=3
TechLevel=1
[HORNET]
Strength=75
Cost=50
Spawned=yes
Owner=Americans,Russians
Primary=Gun
TechLevel=1
[JET]
Strength=150
Cost=1200
Speed=14
Ammo=1
AirportBound=yes
Owner=Americans,Russians
Prerequisite=AIRF
Primary=Gun
TechLevel=1
[ZEP]
Strength=2000
Armor=heavy
Cost=2000
Speed=2
Owner=Americans,Russians
Primary=Gun
TechLevel=1
[FlakGun]
Damage=50
ROF=20
Range=8
Projectile=FlakProj
Warhead=FlakWH
[Gun]
Damage=90
ROF=65
Range=6
Projectile=Cannon
Warhead=AP
[Cannon]
AG=yes
[FlakProj]
AA=yes
AG=no
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[FlakWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

struct Base {
    sim: Simulation,
    rules: RuleSet,
    profiles: model::Profiles,
    owner: InternedId,
}

/// The Russians' construction yard and airfield; the Americans are the
/// enemy.
fn base() -> Base {
    base_with_rules(RULES)
}

fn base_with_rules(ini: &str) -> Base {
    base_with_types(RuleSet::from_ini(&clear_ground_ini(ini)).unwrap())
}

fn base_with_types(rules: RuleSet) -> Base {
    let mut sim = rival_arena(&rules, 23);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(5_000);
    }
    sim.spawn_object("NACNST", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("AIRF", "Russians", 10, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("POWR", "Russians", 6, 10, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    Base {
        sim,
        rules,
        profiles,
        owner,
    }
}

impl Base {
    fn index(&self, name: &str) -> i32 {
        self.rules.object(name).unwrap().base_plan_type_index
    }

    fn think(&self, tuning: &BrainTuning, state: &mut CommanderState) {
        think(
            &self.sim,
            &self.rules,
            &self.profiles,
            tuning,
            self.owner,
            state,
            Dice::new(1),
            true,
        );
    }

    fn view(&self) -> view::View {
        view::View::read(
            &self.sim,
            &self.rules,
            &self.profiles,
            self.owner,
            false,
            false,
        )
        .unwrap()
    }
}

fn tuning(air_defense: bool, air_lessons: bool) -> BrainTuning {
    BrainTuning {
        smart_macro: false,
        air_defense,
        air_lessons,
        ..BrainTuning::default()
    }
}

/// The exact choice: the cheapest base defense that hits aircraft, not a
/// cheaper one that does not; and what the standing ones cost.
#[test]
fn the_wanted_anti_aircraft_defense_is_the_cheapest_that_hits_aircraft() {
    let mut base = base();
    let view = base.view();
    assert_eq!(
        anti_air_defense(&base.sim, &base.rules, &view, &base.profiles),
        Some(base.index("NAFLAK"))
    );
    assert_eq!(anti_air_defenses(&view, &base.profiles), 0);
    base.sim
        .spawn_object("NAFLAK", "Russians", 14, 6, 0, &base.rules)
        .unwrap();
    base.sim
        .spawn_object("PILL", "Russians", 14, 10, 0, &base.rules)
        .unwrap();
    assert_eq!(anti_air_defenses(&base.view(), &base.profiles), 1000);
}

/// Through a commander think: a Kirov over its base makes it
/// want a flak cannon, until its flak outweighs the Kirov; without the key,
/// it never does.
#[test]
fn a_kirov_over_the_base_wants_a_flak_cannon() {
    let mut base = base();
    let flak = base.index("NAFLAK");
    let mut quiet = CommanderState::default();
    base.think(&tuning(true, false), &mut quiet);
    assert_ne!(quiet.wanted_building, Some(flak));

    base.sim
        .spawn_object("ZEP", "Americans", 9, 9, 0, &base.rules)
        .unwrap();
    let mut state = CommanderState::default();
    base.think(&tuning(true, false), &mut state);
    assert_eq!(state.wanted_building, Some(flak));

    let mut off = CommanderState::default();
    base.think(&tuning(false, false), &mut off);
    assert_ne!(off.wanted_building, Some(flak));

    // One flak cannon ($1,000) is still short of a Kirov ($2,000); two are
    // not.
    base.sim
        .spawn_object("NAFLAK", "Russians", 14, 6, 0, &base.rules)
        .unwrap();
    let mut state = CommanderState::default();
    base.think(&tuning(true, false), &mut state);
    assert_eq!(state.wanted_building, Some(flak));
    base.sim
        .spawn_object("NAFLAK", "Russians", 14, 10, 0, &base.rules)
        .unwrap();
    let mut state = CommanderState::default();
    base.think(&tuning(true, false), &mut state);
    assert_ne!(state.wanted_building, Some(flak));
}

#[test]
fn air_defense_selects_the_cheapest_tower_that_fits_power_and_caps() {
    // The cheap flak needs 250 power, but we have only 200.
    let mut base = base_with_rules(&RULES.replacen("Power=-50", "Power=-250", 1));
    base.sim
        .spawn_object("ZEP", "Americans", 9, 9, 0, &base.rules)
        .unwrap();
    let wanted = |base: &Base, caps| {
        let mut state = CommanderState::default();
        base.think(
            &BrainTuning {
                tower_caps: caps,
                ..tuning(true, false)
            },
            &mut state,
        );
        state.wanted_building
    };
    assert_eq!(wanted(&base, false), Some(base.index("NAFLAK")));
    assert_eq!(wanted(&base, true), Some(base.index("NASAM")));

    // One missile site already fills the powered cap. The bomber
    // still outweighs it, so the air-defense priority must check both.
    base.sim
        .spawn_object("NASAM", "Russians", 22, 6, 0, &base.rules)
        .unwrap();
    let choice = wanted(&base, true);
    assert_ne!(choice, Some(base.index("NAFLAK")));
    assert_ne!(choice, Some(base.index("NASAM")));
}

/// The flak cannon it wants through a think, with `TowerCaps=` as `caps`.
fn wants_flak_with(base: &Base, caps: bool) -> bool {
    let mut state = CommanderState::default();
    let tuning = BrainTuning {
        tower_caps: caps,
        ..tuning(true, false)
    };
    base.think(&tuning, &mut state);
    state.wanted_building == Some(base.index("NAFLAK"))
}

/// The flak cannon it wants through a think, with `TowerCaps=`.
fn wants_flak(base: &Base) -> bool {
    wants_flak_with(base, true)
}

/// Through a commander think (`AirDefense=` with `TowerCaps=`): six Kirovs
/// over its base call for at most four defenses that hit aircraft; with
/// four standing out of reach of the base it wants no fifth, with three it
/// wants one. Without `TowerCaps=`, four flak cannons ($4,000) are short of
/// the Kirovs ($12,000) and it wants a fifth.
#[test]
fn kirovs_want_no_flak_past_four() {
    let base_with = |flaks: &[(u16, u16)]| {
        let mut base = base();
        base.sim
            .spawn_object("POWR", "Russians", 2, 14, 0, &base.rules)
            .unwrap();
        for x in 7..13 {
            base.sim
                .spawn_object("ZEP", "Americans", x, 8, 0, &base.rules)
                .unwrap();
        }
        for &(x, y) in flaks {
            base.sim
                .spawn_object("NAFLAK", "Russians", x, y, 0, &base.rules)
                .unwrap();
        }
        base
    };
    let far = [(22, 2), (22, 6), (22, 10), (22, 14)];
    assert!(wants_flak(&base_with(&far[..3])));
    assert!(!wants_flak(&base_with(&far)));
    assert!(wants_flak_with(&base_with(&far), false));
}

/// Through a commander think (`AirDefense=` with `TowerCaps=`): a
/// Carrier's three Hornets over its base weigh its 2000, not their own 150.
/// That calls for two defenses that hit aircraft: with one flak cannon
/// standing out of their reach it wants a second, with two none.
#[test]
fn a_carriers_hornets_raise_the_anti_aircraft_cap() {
    let base_with = |flaks: &[(u16, u16)]| {
        let mut base = base();
        for x in 8..11 {
            base.sim
                .spawn_object("HORNET", "Americans", x, 8, 0, &base.rules)
                .unwrap();
        }
        for &(x, y) in flaks {
            base.sim
                .spawn_object("NAFLAK", "Russians", x, y, 0, &base.rules)
                .unwrap();
        }
        base
    };
    let far = [(22, 2), (22, 10)];
    let one = base_with(&far[..1]);
    let mut state = CommanderState::default();
    one.think(
        &BrainTuning {
            tower_caps: true,
            ..tuning(true, false)
        },
        &mut state,
    );
    let towers = crate::sim::ai_tower_caps::Towers::of(
        one.sim.entities(),
        one.sim.interner(),
        &one.rules,
        one.owner,
        Some(&state.memory),
        0,
        false,
    );
    assert_eq!(towers.air.value, 1998);
    assert_eq!(towers.anti_air_cap(), 2);
    assert_eq!(state.wanted_building, Some(one.index("NAFLAK")));
    assert!(!wants_flak(&base_with(&far)));
}

/// Through a commander think (`AirDefense=`): rocketeers waiting 12 cells
/// off its buildings, out of their guns' reach, ask for no flak cannon; at
/// its buildings they do.
#[test]
fn rocketeers_waiting_off_the_base_want_no_flak_cannon() {
    let mut base = base();
    for x in 6..10 {
        base.sim
            .spawn_object("ROCK", "Americans", x, 22, 0, &base.rules)
            .unwrap();
    }
    assert!(!wants_flak(&base));
    let mut base = self::base();
    for x in 6..10 {
        base.sim
            .spawn_object("ROCK", "Americans", x, 16, 0, &base.rules)
            .unwrap();
    }
    assert!(wants_flak(&base));
}

/// Through a commander think (`AirDefense=`): three Kirovs over its base
/// outweigh two flak cannons; it wants a third while they stand out of
/// reach of what the Kirovs threaten, not while both reach all of it.
#[test]
fn kirovs_over_a_covered_base_want_no_more_flak() {
    let kirovs = |base: &mut Base| {
        for x in 8..11 {
            base.sim
                .spawn_object("ZEP", "Americans", x, 8, 0, &base.rules)
                .unwrap();
        }
    };
    let mut far = base();
    kirovs(&mut far);
    for cell in [(22, 4), (22, 12)] {
        far.sim
            .spawn_object("NAFLAK", "Russians", cell.0, cell.1, 0, &far.rules)
            .unwrap();
    }
    assert!(wants_flak(&far));
    let mut near = base();
    kirovs(&mut near);
    for cell in [(8, 4), (8, 12)] {
        near.sim
            .spawn_object("NAFLAK", "Russians", cell.0, cell.1, 0, &near.rules)
            .unwrap();
    }
    assert!(!wants_flak(&near));
}

/// Through a commander think (`AirDefense=`): a Kirov over its base wants
/// no flak cannon while its power has no room for one.
#[test]
fn a_kirov_wants_no_flak_without_power_for_it() {
    let mut base = base();
    base.sim
        .spawn_object("ZEP", "Americans", 9, 9, 0, &base.rules)
        .unwrap();
    assert!(wants_flak(&base));
    base.sim
        .spawn_object("LAB", "Russians", 14, 14, 0, &base.rules)
        .unwrap();
    assert!(!wants_flak(&base));
}

/// Through a commander think: with two places its fliers were lost lately,
/// its airfield builds no new jets; one place, an old loss, or the key off
/// leave the jets on its list.
#[test]
fn two_lost_strikes_lately_stop_new_jets() {
    let base = base();
    let jet = base
        .rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Aircraft, "JET")
        .unwrap();
    let frame = base.sim.session().binary_frame();
    let jets = |air_lessons: bool, marks: &[((u16, u16), u32)]| {
        let mut state = CommanderState::default();
        state.army.drop_fails = marks.to_vec();
        base.think(&tuning(false, air_lessons), &mut state);
        state.plan.aircraft.contains(&jet)
    };
    let two = [((40, 40), frame), ((50, 50), frame)];
    assert!(jets(false, &[]));
    assert!(jets(true, &[]));
    assert!(jets(true, &two[..1]));
    assert!(!jets(true, &two));
    assert!(jets(false, &two));
}

fn coastal_base(ini: &str) -> Base {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &clear_ground_ini(ini),
        &crate::rules::ini_parser::IniFile::from_str(
            "[NACNST]\nFoundation=2x2\n[AIRF]\nFoundation=2x2\n[POWR]\nFoundation=1x1\n\
             [NAFLAK]\nFoundation=1x1\n[NASAM]\nFoundation=1x1\n",
        ),
    )
    .unwrap();
    let mut base = base_with_types(rules);
    *base.sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    base
}

fn missile_rules() -> String {
    RULES
        .replace("[NAFLAK]", "[NAFLAK]\nAdjacent=4")
        .replace("[NASAM]", "[NASAM]\nAdjacent=4")
        .replace("[NACNST]", "[NACNST]\nBaseNormal=yes")
        .replace("[CARRIER]", "[CARRIER]\nNaval=yes\nPrimary=Launch")
        .replace("SpawnsNumber=3", "SpawnsNumber=2")
        .replace("[HORNET]", "[HORNET]\nMissileSpawn=yes")
        .replace(
            "[Cannon]",
            "[Launch]\nRange=25\nSpawner=yes\nProjectile=Cannon\n[Cannon]",
        )
}

#[test]
fn a_wounded_launcher_still_needs_a_working_interceptor_and_power() {
    let ini = missile_rules();
    let mut base = coastal_base(&ini);
    let ship = base
        .sim
        .spawn_object("CARRIER", "Americans", 18, 8, 0, &base.rules)
        .unwrap();
    base.sim
        .entities_mut_for_test()
        .health_mut_for_test(ship)
        .unwrap()
        .set_for_test(1);
    // Already more expensive than the damaged ship, but too far away.
    base.sim
        .spawn_object("NAFLAK", "Russians", 22, 16, 0, &base.rules)
        .unwrap();
    let choose = |base: &mut Base, power, next_gen| {
        let mut grid = crate::sim::power_system::PowerState::default();
        grid.set_total_output_for_test(power);
        base.sim
            .power_states_mut_for_test()
            .insert(base.owner, grid);
        let mut state = CommanderState::default();
        base.think(
            &BrainTuning {
                next_gen,
                tower_caps: true,
                ..tuning(true, false)
            },
            &mut state,
        );
        state.wanted_building
    };
    let gun = Some(base.index("NAFLAK"));
    assert_eq!(choose(&mut base, 50, true), gun);
    assert_ne!(choose(&mut base, 49, true), gun);
    assert_ne!(choose(&mut base, 50, false), gun);
    for option in [
        "CanPassiveAquire=no",
        "CanBeOccupied=yes",
        "Primary=ShortRange",
        "Primary=Cramped",
    ] {
        let selected = if option.starts_with("Primary=") {
            option.to_owned()
        } else {
            format!("Primary=FlakGun\n{option}")
        };
        let mut alt = coastal_base(&ini
            .replacen("Primary=FlakGun", &selected, 1)
            .replace("[Cannon]","[ShortRange]\nDamage=50\nRange=2\nProjectile=FlakProj\nWarhead=AP\n\
                                [Cramped]\nDamage=50\nRange=3\nProjectile=FlakProj\nWarhead=AP\n[Cannon]"));
        if option == "Primary=Cramped" {
            // The one-cell ring leaves only cardinal approaches at
            // distance two. Block the near side of the power plant.
            for cell in [(9, 6), (13, 6), (8, 10), (8, 9), (8, 11)] {
                alt.sim
                    .spawn_object("PILL", "Russians", cell.0, cell.1, 0, &alt.rules)
                    .unwrap();
            }
        }
        alt.sim
            .spawn_object("CARRIER", "Americans", 18, 8, 0, &alt.rules)
            .unwrap();
        let other = Some(alt.index("NASAM"));
        assert_eq!(choose(&mut alt, 50, true), other, "{option}");
    }
}

#[test]
fn naval_missiles_need_a_warhead_that_can_acquire_them() {
    let ini = missile_rules().replace("MissileSpawn=yes", "MissileSpawn=yes\nArmor=special_2")
        .replace("[FlakWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%",
            "[FlakWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,0%")
        .replace("Primary=FlakGun\nTechLevel=1\n[PILL]",
            "Primary=SAM\nTechLevel=1\n[SAM]\nDamage=60\nRange=9\nProjectile=FlakProj\nWarhead=AP\n[PILL]");
    let mut base = coastal_base(&ini);
    base.sim
        .spawn_object("CARRIER", "Americans", 18, 8, 0, &base.rules)
        .unwrap();
    let mut grid = crate::sim::power_system::PowerState::default();
    grid.set_total_output_for_test(50);
    base.sim
        .power_states_mut_for_test()
        .insert(base.owner, grid);
    let mut state = CommanderState::default();
    base.think(
        &BrainTuning {
            next_gen: true,
            tower_caps: true,
            ..tuning(true, false)
        },
        &mut state,
    );
    assert_eq!(state.wanted_building, Some(base.index("NASAM")));
}

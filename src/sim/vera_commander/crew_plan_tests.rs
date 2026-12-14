use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::intern::StringInterner;
use crate::sim::vera_commander::model::{Force, Profiles, edge};

/// An IFV whose missiles hit tanks and aircraft, a Sniper that sets it to a
/// rifle against infantry, a GI, a fast rifleman, and heavy tanks that run
/// infantry over, after the retail rules.
pub(in crate::sim::vera_commander) const SNIPER_RULES: &str = "\
[InfantryTypes]
0=SNIPE
1=E1
2=RUNNER
[VehicleTypes]
0=FV
1=HTNK
[Warheads]
0=SA
1=HE
2=AP
3=HollowPoint
[SNIPE]
Strength=125
Armor=none
Cost=600
Speed=4
Crushable=yes
Primary=AWP
IFVMode=5
[E1]
Strength=125
Armor=none
Cost=200
Speed=4
Crushable=yes
Primary=M60
IFVMode=2
[RUNNER]
Strength=125
Armor=none
Cost=200
Speed=10
Crushable=yes
Primary=BigRifle
IFVMode=2
[FV]
Strength=200
Armor=light
Cost=600
Speed=10
Passengers=1
SizeLimit=1
Gunner=yes
TurretCount=4
WeaponCount=6
Weapon1=HoverMissile
Weapon3=CRM60
Weapon6=AWPE
[HTNK]
Strength=400
Armor=heavy
Cost=900
Speed=6
Crusher=yes
Primary=120mm
[AWP]
Damage=125
ROF=150
Range=14
Projectile=InvisibleLow
Warhead=HollowPoint
[AWPE]
Damage=125
ROF=60
Range=14
Projectile=InvisibleLow
Warhead=HollowPoint
[M60]
Damage=15
ROF=20
Range=4
Projectile=InvisibleLow
Warhead=SA
[BigRifle]
Damage=60
ROF=20
Range=5
Projectile=InvisibleLow
Warhead=SA
[CRM60]
Damage=25
ROF=15
Range=6
Projectile=InvisibleLow
Warhead=SA
[HoverMissile]
Damage=25
ROF=50
Range=6
Burst=2
Projectile=AAHeatSeeker2
Warhead=HE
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
[SA]
Verses=100%,80%,80%,50%,25%,25%,75%,50%,25%,100%,100%
[HE]
CellSpread=.5
PercentAtMax=.5
Verses=100%,100%,100%,70%,70%,35%,75%,40%,20%,80%,100%
[AP]
CellSpread=.3
PercentAtMax=.5
Verses=25%,25%,15%,75%,100%,100%,65%,45%,60%,60%,100%
[HollowPoint]
Verses=100%,50%,50%,1%,1%,1%,1%,1%,1%,1%,50%
";

fn sniper_profiles() -> (StringInterner, Profiles) {
    let rules = RuleSet::from_ini(&IniFile::from_str(SNIPER_RULES)).unwrap();
    let mut interner = StringInterner::new();
    for name in ["SNIPE", "E1", "RUNNER", "FV", "HTNK"] {
        interner.intern(name);
    }
    let profiles = Profiles::new(&interner, &rules);
    (interner, profiles)
}

/// `count` full-health units of each `(name, count)`.
fn force(interner: &StringInterner, profiles: &Profiles, mix: &[(&str, usize)]) -> Force {
    let mut force = Force::default();
    for &(name, count) in mix {
        let id = interner.get(name).unwrap();
        let profile = profiles.get(id).unwrap();
        for _ in 0..count {
            force.add(id, profile, profile.hp);
        }
    }
    force
}

/// Against tanks, the old weighing kept a Sniper out of its IFV: from
/// inside it trades the IFV's missiles for a rifle that hardly scratches a
/// tank. Weighed against the IFV's hull, with the Sniper walking at its
/// speed's share and run over by the tanks, it boards.
#[test]
fn a_sniper_boards_its_ifv_against_tanks() {
    let (interner, profiles) = sniper_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let (snipe, fv) = (id("SNIPE"), id("FV"));
    let (sniper, ifv) = (profiles.get(snipe).unwrap(), profiles.get(fv).unwrap());
    let army = force(
        &interner,
        &profiles,
        &[("HTNK", 2), ("FV", 1), ("SNIPE", 1), ("E1", 4)],
    );
    let tanks = force(&interner, &profiles, &[("HTNK", 4), ("E1", 2)]);
    // The old test: the army with it aboard against the army as it stands.
    let mut with = army.clone();
    assert!(board(&mut with, &profiles, snipe, sniper.hp, fv, ifv.hp));
    let current = edge(&army, &tanks, &profiles);
    assert!(
        !gains(edge(&with, &tanks, &profiles) - current, current),
        "the IFV's missiles kept the Sniper out"
    );
    // `CrewPlan=`: aboard, against the hull and the Sniper walking.
    let (gain, against, aboard_force) =
        aboard(&army, &tanks, &profiles, snipe, sniper.hp, fv, ifv.hp).unwrap();
    assert!(gains(gain, against), "{gain} over {against}");
    assert_eq!(aboard_force.value, with.value);
    // The factories plan the Sniper for the IFV by the same test.
    let mut empty = army.clone();
    empty.remove(Part::Plain(snipe), sniper, sniper.hp);
    assert!(would_board(&empty, &tanks, &profiles, fv, snipe));
    assert_eq!(
        boarding_crew(
            &force(&interner, &profiles, &[("HTNK", 2)]),
            &tanks,
            &profiles,
            fv,
            &[(snipe, 600)],
        ),
        vec![(snipe, 600)]
    );
}

/// Against tanks alone, which its rifle hardly scratches from either place,
/// the Sniper still boards: aboard, the tanks neither run it over nor leave
/// it behind.
#[test]
fn a_sniper_boards_its_ifv_against_tanks_alone() {
    let (interner, profiles) = sniper_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let army = force(&interner, &profiles, &[("HTNK", 2), ("FV", 1)]);
    let tanks = force(&interner, &profiles, &[("HTNK", 4)]);
    assert!(would_board(&army, &tanks, &profiles, id("FV"), id("SNIPE")));
}

/// Infantry as fast as the carrier that fires harder on foot than from
/// inside stays out, and nothing is planned for it: walking, it neither
/// falls behind nor gives up its rifle.
#[test]
fn infantry_that_does_more_on_foot_stays_out() {
    let (interner, profiles) = sniper_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let infantry = force(&interner, &profiles, &[("E1", 6)]);
    let army = force(&interner, &profiles, &[("HTNK", 1), ("FV", 1)]);
    assert!(!would_board(
        &army,
        &infantry,
        &profiles,
        id("FV"),
        id("RUNNER")
    ));
    assert!(
        boarding_crew(
            &force(&interner, &profiles, &[("HTNK", 1)]),
            &infantry,
            &profiles,
            id("FV"),
            &[(id("RUNNER"), 200)],
        )
        .is_empty()
    );
    // With no enemy known nothing boards, as `FillCarriers=` has it.
    assert!(!would_board(
        &army,
        &Force::default(),
        &profiles,
        id("FV"),
        id("SNIPE")
    ));
}

/// A hull is the carrier firing nothing: its armor and health count, its
/// weapons do not.
#[test]
fn a_hull_fires_nothing() {
    let (interner, profiles) = sniper_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let ifv = profiles.get(id("FV")).unwrap();
    let hull = profiles.part(Part::Hull(id("FV"))).unwrap();
    let tank = profiles.get(id("HTNK")).unwrap();
    assert!(ifv.rate_vs(tank) > 0);
    assert_eq!(hull.rate_vs(tank), 0);
    assert!(!hull.hits_air());
    assert_eq!(
        (
            hull.air_range,
            hull.deployed_range,
            hull.repair_range,
            hull.splash,
            hull.parasite,
            hull.drains_buildings,
        ),
        (0, 0, 0, 0, false, false)
    );
    assert_eq!(
        (hull.hp, hull.armor, hull.cost),
        (ifv.hp, ifv.armor, ifv.cost)
    );
    assert_eq!(tank.rate_vs(hull), tank.rate_vs(ifv));
    // Only `Gunner=` carriers have one.
    assert!(profiles.part(Part::Hull(id("HTNK"))).is_none());
}

/// Against an all-air or air-heavy enemy, ground-only infantry must not board
/// and disarm an empty anti-aircraft IFV purely for hull health, while
/// against a ground-heavy army with a lone aircraft a Sniper still boards.
#[test]
fn ground_only_gunners_do_not_disarm_aa_ifvs_against_air() {
    let air_rules = format!(
        "{SNIPER_RULES}[AircraftTypes]
0=ROCKE
[ROCKE]
Strength=200
Armor=light
Cost=600
Speed=12
Primary=RocketeerGun
[RocketeerGun]
Damage=15
ROF=15
Range=6
Projectile=AAHeatSeeker2
Warhead=SA
"
    );
    let rules = RuleSet::from_ini(&IniFile::from_str(&air_rules)).unwrap();
    let mut interner = StringInterner::new();
    for name in ["SNIPE", "E1", "FV", "HTNK", "ROCKE"] {
        interner.intern(name);
    }
    let profiles = Profiles::new(&interner, &rules);
    let id = |name: &str| interner.get(name).unwrap();
    let (fv, e1, snipe, rocke, htnk) = (id("FV"), id("E1"), id("SNIPE"), id("ROCKE"), id("HTNK"));

    // Air-hull fires only at flying targets.
    let air_hull = profiles.part(Part::AirHull(fv)).unwrap();
    assert!(air_hull.rate_vs(profiles.get(rocke).unwrap()) > 0);
    assert_eq!(air_hull.rate_vs(profiles.get(htnk).unwrap()), 0);
    assert!(profiles.part(Part::AirHull(htnk)).is_none());

    // All-air enemy: neither GI nor Sniper boards an AA IFV even with a 2nd IFV present.
    let two_ifvs = force(&interner, &profiles, &[("FV", 2)]);
    let all_air = force(&interner, &profiles, &[("ROCKE", 4)]);
    assert!(!would_board(&two_ifvs, &all_air, &profiles, fv, e1));
    assert!(!would_board(&two_ifvs, &all_air, &profiles, fv, snipe));
    assert!(
        boarding_crew(
            &force(&interner, &profiles, &[("FV", 1)]),
            &all_air,
            &profiles,
            fv,
            &[(e1, 200), (snipe, 600)],
        )
        .is_empty()
    );

    // Air-heavy mixed enemy (6 Rocketeers + 1 GI): GI must not disarm an AA IFV.
    let air_heavy = force(&interner, &profiles, &[("ROCKE", 6), ("E1", 1)]);
    assert!(!would_board(&two_ifvs, &air_heavy, &profiles, fv, e1));

    // Ground-heavy enemy with a lone Rocketeer: Sniper still boards its IFV.
    let ground_heavy = force(
        &interner,
        &profiles,
        &[("HTNK", 4), ("E1", 6), ("ROCKE", 1)],
    );
    let mixed_army = force(&interner, &profiles, &[("HTNK", 2), ("FV", 2)]);
    assert!(would_board(
        &mixed_army,
        &ground_heavy,
        &profiles,
        fv,
        snipe
    ));
}

/// A Brutal VERA house (Russians, yard at 10,10) at home with `own`, and
/// the enemy (Americans) it remembers far off: four heavy tanks and a GI.
fn home_arena(
    own: &[(&str, u16, u16)],
) -> (
    RuleSet,
    crate::sim::world::Simulation,
    InternedId,
    super::super::CommanderState,
    Vec<u64>,
) {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nSide=GDI\n[Americans]\nSide=Nod\n\
         [BuildingTypes]\n0=GACNST\n\
         [GACNST]\nStrength=1000\nCost=2500\nConstructionYard=yes\n{SNIPER_RULES}"
    )))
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
        house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
        house.set_base_center_for_test(Some((10, 10)));
    }
    sim.spawn_object("GACNST", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let ids = own
        .iter()
        .map(|&(name, x, y)| sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap())
        .collect();
    let mut state = super::super::CommanderState::default();
    for (index, name) in ["HTNK", "HTNK", "HTNK", "HTNK", "E1"].iter().enumerate() {
        let type_id = sim.interner().get(name).unwrap();
        state.memory.objects.insert(
            9000 + index as u64,
            super::super::view::Remembered {
                owner: enemy,
                type_id,
                cell: (40, 40),
                hp: if *name == "E1" { 125 } else { 400 },
                seen: 0,
                building: false,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }
    (rules, sim, owner, state, ids)
}

/// One think of `owner` with `CrewPlan=` set as `crew_plan`: its orders and
/// the state it leaves.
fn think_with(
    rules: &RuleSet,
    sim: &crate::sim::world::Simulation,
    owner: InternedId,
    state: &super::super::CommanderState,
    crew_plan: bool,
) -> (
    Vec<Vec<crate::sim::command::CommandEnvelope>>,
    super::super::CommanderState,
) {
    let tuning = crate::rules::vera_ai::BrainTuning {
        fill_carriers: true,
        crew_plan,
        ..crate::rules::vera_ai::BrainTuning::default()
    };
    let profiles = Profiles::new(sim.interner(), rules);
    let mut state = state.clone();
    let orders = super::super::think(
        sim,
        rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        super::super::Dice::new(1),
        true,
    );
    (orders, state)
}

/// An empty IFV at home with a Sniper beside it and heavy tanks, the enemy
/// known to field heavy tanks: in a think with `CrewPlan=` the Sniper
/// boards the IFV; without, the IFV's missiles keep it out.
#[test]
fn a_think_boards_a_sniper_into_its_empty_ifv_against_tanks() {
    let (rules, sim, owner, state, ids) = home_arena(&[
        ("FV", 14, 14),
        ("SNIPE", 15, 15),
        ("HTNK", 13, 15),
        ("HTNK", 15, 13),
    ]);
    let (ifv, sniper) = (ids[0], ids[1]);
    let (_, on) = think_with(&rules, &sim, owner, &state, true);
    assert_eq!(
        on.army.boarding.get(&sniper).map(|&(carrier, _)| carrier),
        Some(ifv),
        "with CrewPlan= the Sniper boards its IFV"
    );
    let (_, off) = think_with(&rules, &sim, owner, &state, false);
    assert!(
        !off.army.boarding.contains_key(&sniper),
        "without CrewPlan= the IFV's missiles keep the Sniper out"
    );
}

/// An army of tanks alone, with no carrier and no infantry: `CrewPlan=`
/// changes nothing a think does.
#[test]
fn a_think_with_tanks_alone_is_the_same_either_way() {
    let (rules, sim, owner, state, _) =
        home_arena(&[("HTNK", 13, 15), ("HTNK", 15, 13), ("HTNK", 14, 16)]);
    let (on_orders, on) = think_with(&rules, &sim, owner, &state, true);
    let (off_orders, off) = think_with(&rules, &sim, owner, &state, false);
    assert_eq!(on_orders, off_orders);
    assert_eq!(on.army.orders, off.army.orders);
    assert!(on.army.boarding.is_empty() && off.army.boarding.is_empty());
}

/// The factories' plan (barracks and war factory at home, with `own`
/// standing) against six GIs, with `CrewPlan=` set as `crew_plan` and the
/// army's carriers waiting for a gunner of `gunner_seats`: the plan's notes.
fn plan_notes(
    own: &[(&str, u16, u16)],
    gunner_seats: &[&str],
    credits: i32,
    crew_plan: bool,
) -> Vec<String> {
    use crate::rules::vera_ai::{AiProfile, BrainTuning};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::vera_commander::production::{Factories, Situation, plan};
    // An ACE as fast as the IFV, whose rifle does more on foot than the
    // IFV's sniper rifle it sets (`IFVMode=5`), which far beats the IFV's
    // own missiles here.
    let mut units = SNIPER_RULES
        .replace("2=RUNNER\n", "2=RUNNER\n3=ACE\n")
        .replace("[HoverMissile]\nDamage=25\n", "[HoverMissile]\nDamage=2\n")
        + "[ACE]\nStrength=125\nArmor=none\nCost=100\nSpeed=10\nCrushable=yes\nPrimary=BigRifle\nIFVMode=5\n";
    for name in ["SNIPE", "E1", "RUNNER", "ACE", "FV", "HTNK"] {
        units = units.replace(
            &format!("[{name}]\n"),
            &format!("[{name}]\nOwner=Russians\nTechLevel=1\n"),
        );
    }
    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nSide=GDI\n[Americans]\nSide=Nod\n\
         [BuildingTypes]\n0=GACNST\n1=GAPILE\n2=GAWEAP\n\
         [GACNST]\nStrength=1000\nCost=2500\nOwner=Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [GAPILE]\nStrength=500\nCost=500\nOwner=Russians\nFactory=InfantryType\nTechLevel=1\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nOwner=Russians\nFactory=UnitType\nTechLevel=1\n{units}"
    )))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(credits);
    }
    for (name, x, y) in [("GACNST", 6, 6), ("GAPILE", 10, 6), ("GAWEAP", 14, 6)]
        .into_iter()
        .chain(own.iter().copied())
    {
        sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap();
    }
    let profiles = Profiles::new(sim.interner(), &rules);
    let view =
        super::super::view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    let e1 = sim.interner().get("E1").unwrap();
    let mut enemy = Force::default();
    for _ in 0..6 {
        enemy.add(e1, profiles.get(e1).unwrap(), 125);
    }
    let situation = Situation {
        enemy: enemy.clone(),
        enemy_units: enemy,
        land_reach: true,
        gunner_seats: gunner_seats
            .iter()
            .map(|name| sim.interner().get(name).unwrap())
            .collect(),
        ..Situation::default()
    };
    let tuning = BrainTuning {
        fill_carriers: true,
        crew_plan,
        ..BrainTuning::default()
    };
    plan(
        &sim, &rules, &view, &profiles, &factories, &situation, &tuning,
    )
    .1
}

/// Against infantry an ACE, as fast as the IFV, does more on foot than as
/// its gunner, so it never boards one: with `CrewPlan=` the factories
/// neither pair a new IFV with it nor build it for an IFV's free seat;
/// without, they do both.
#[test]
fn the_factories_plan_no_crew_that_would_not_board() {
    let joined = |notes: Vec<String>| notes.join(" ");
    // A new IFV, weighed with the crew it would take.
    let tanks = [("HTNK", 12, 12), ("HTNK", 13, 12)];
    let off = joined(plan_notes(&tanks, &[], 20_000, false));
    let on = joined(plan_notes(&tanks, &[], 20_000, true));
    assert!(off.contains("FV+ACE"), "{off}");
    assert!(!on.contains("FV+ACE"), "{on}");
    // An IFV waiting at home for its gunner, the barracks waiting for it.
    let waiting = [("HTNK", 12, 12), ("HTNK", 13, 12), ("FV", 14, 12)];
    let off = joined(plan_notes(&waiting, &["FV"], 500, false));
    let on = joined(plan_notes(&waiting, &["FV"], 500, true));
    assert!(off.contains("ACE>FV"), "{off}");
    assert!(!on.contains("ACE>FV"), "{on}");
}

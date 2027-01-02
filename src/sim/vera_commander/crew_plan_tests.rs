use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::intern::StringInterner;
use crate::sim::vera_commander::model::{Force, Profiles, edge};

/// An IFV whose missiles hit tanks and aircraft, a Sniper that sets it to a
/// rifle against infantry, a GI, Tanya as a fast rifleman, and heavy tanks
/// that run infantry over, after the retail rules.
pub(in crate::sim::vera_commander) const SNIPER_RULES: &str = "\
[InfantryTypes]
0=SNIPE
1=E1
2=TANY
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
[TANY]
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
    for name in ["SNIPE", "E1", "TANY", "FV", "HTNK"] {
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

/// Enemy infantry give the gunner targets even when tanks outnumber them.
#[test]
fn a_sniper_boards_its_ifv_against_a_mixed_force() {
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

/// Keep the missiles when no target is eligible for the gunner.
#[test]
fn tanks_alone_do_not_call_for_a_sniper_crew() {
    let (interner, profiles) = sniper_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let army = force(&interner, &profiles, &[("HTNK", 2), ("FV", 1)]);
    let tanks = force(&interner, &profiles, &[("HTNK", 4)]);
    assert!(!would_board(&army, &tanks, &profiles, id("FV"), id("SNIPE")));
    assert!(boarding_crew(&army, &tanks, &profiles, id("FV"), &[(id("SNIPE"), 600)]).is_empty());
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
        id("TANY")
    ));
    assert!(
        boarding_crew(
            &force(&interner, &profiles, &[("HTNK", 1)]),
            &infantry,
            &profiles,
            id("FV"),
            &[(id("TANY"), 200)],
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

/// [`SNIPER_RULES`] with the other gunners an IFV may take: a Guardian GI
/// that deploys to fire and sets its missile launcher, a Shock Trooper that
/// sets its electric bolt against vehicles, a Navy SEAL with C4 that sets
/// its submachine gun, an engineer that sets its repair gun for heavy
/// armor; and a Battle Fortress whose passengers fire out of it.
pub(in crate::sim::vera_commander) fn crew_rules() -> String {
    SNIPER_RULES
        .replace(
            "2=TANY\n",
            "2=TANY\n3=GGI\n4=SHK\n5=GHOST\n6=ENGINEER\n7=CLEG\n8=OTHER\n",
        )
        .replace("1=HTNK\n", "1=HTNK\n2=BFRT\n")
        .replace(
            "3=HollowPoint\n",
            "3=HollowPoint\n4=Mechanical\n5=ChronoBeam\n",
        )
        .replace("WeaponCount=6\n", "WeaponCount=11\n")
        .replace(
            "Weapon3=CRM60\n",
            "Weapon2=RepairBullet\nWeapon3=CRM60\nWeapon4=CRMissile\nWeapon5=CRMP5\n",
        )
        .replace(
            "Weapon6=AWPE\n",
            "Weapon6=AWPE\nWeapon7=CRElectricBolt\nWeapon11=CRNeutronRifle\n",
        )
        + "[CLEG]
Strength=125
Cost=1500
Speed=5
IFVMode=10
Primary=NeutronRifle
[NeutronRifle]
Damage=8
ROF=120
Range=5
Projectile=InvisibleLow
Warhead=ChronoBeam
[CRNeutronRifle]
Damage=5
ROF=120
Range=6
Projectile=InvisibleLow
Warhead=ChronoBeam
[ChronoBeam]
Temporal=yes
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,0%
[OTHER]
Strength=100
[ENGINEER]
Strength=75
Armor=none
Cost=500
Speed=4
Crushable=yes
Engineer=yes
IFVMode=1
[RepairBullet]
Damage=-25
ROF=40
Range=4
Projectile=InvisibleLow
Warhead=Mechanical
[Mechanical]
Verses=0%,0%,0%,0%,0%,100%,0%,0%,0%,0%,0%
[GGI]
Strength=130
Armor=flak
Cost=400
Speed=4
Crushable=yes
Primary=M60
Secondary=GuardianMissile
Deployer=yes
DeployFire=yes
IFVMode=3
[SHK]
Strength=130
Armor=none
Cost=500
Speed=4
Crushable=yes
Primary=ElectricBolt
IFVMode=6
[GHOST]
Strength=125
Armor=none
Cost=1000
Speed=4
Crushable=yes
C4=yes
Primary=MP5
IFVMode=4
[BFRT]
Strength=600
Armor=heavy
Cost=2000
Speed=6
Crusher=yes
OpenTopped=yes
Passengers=5
SizeLimit=1
Primary=120mm
[Para]
Damage=25
ROF=10
Range=5
Projectile=InvisibleLow
Warhead=SA
[GuardianMissile]
Damage=50
ROF=40
Range=7
Projectile=AAHeatSeeker2
Warhead=AP
[CRMissile]
Damage=40
ROF=40
Range=7
Projectile=AAHeatSeeker2
Warhead=AP
[ElectricBolt]
Damage=60
ROF=50
Range=3
Projectile=InvisibleLow
Warhead=AP
[CRElectricBolt]
Damage=60
ROF=40
Range=5
Projectile=InvisibleLow
Warhead=AP
[MP5]
Damage=20
ROF=15
Range=4
Projectile=InvisibleLow
Warhead=SA
[CRMP5]
Damage=25
ROF=12
Range=5
Projectile=InvisibleLow
Warhead=SA
"
}

fn crew_profiles() -> (StringInterner, Profiles) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&crew_rules())).unwrap();
    let mut interner = StringInterner::new();
    for name in [
        "SNIPE", "E1", "TANY", "GGI", "SHK", "GHOST", "ENGINEER", "FV", "HTNK", "BFRT", "CLEG",
        "OTHER",
    ] {
        interner.intern(name);
    }
    let profiles = Profiles::new(&interner, &rules);
    (interner, profiles)
}

#[test]
fn only_its_crew_mans_an_ifv() {
    let (interner, profiles) = crew_profiles();
    let id = |name: &str| interner.get(name).unwrap();
    let (gi, ggi, shk, seal, fv) = (id("E1"), id("GGI"), id("SHK"), id("GHOST"), id("FV"));
    for name in ["SNIPE", "TANY", "SHK", "GHOST", "E1", "GGI", "CLEG"] {
        assert!(profiles.combat_gunner(fv, id(name)), "{name}");
    }
    for name in ["OTHER", "ENGINEER", "FV", "BFRT"] {
        assert!(!profiles.combat_gunner(fv, id(name)), "{name}");
    }
    // An engineer mends from an IFV as a repairer, not as its gunner.
    assert!(profiles.repairs_in(fv, id("ENGINEER")));
    let ifv = profiles.get(fv).unwrap();
    let infantry = force(&interner, &profiles, &[("E1", 6)]);
    let tanks = force(&interner, &profiles, &[("HTNK", 4)]);
    // A Chrono Legionnaire reaches the comparison with its weapon on foot.
    let chrono = id("CLEG");
    let escort = force(&interner, &profiles, &[("CLEG", 1), ("FV", 1)]);
    assert!(
        aboard(
            &escort,
            &tanks,
            &profiles,
            chrono,
            profiles.get(chrono).unwrap().hp,
            fv,
            ifv.hp
        )
        .is_some()
    );
    for (unit, enemy) in [(gi, &infantry), (ggi, &tanks)] {
        let walking = profiles.get(unit).unwrap();
        let mut army = force(&interner, &profiles, &[("HTNK", 1), ("FV", 1)]);
        army.add(unit, walking, walking.hp);
        // Aboard it adds to the army's edge over the IFV's hull with it
        // walking beside at its speed's share, as `CrewPlan=` weighs a
        // gunner.
        let mut with = army.clone();
        assert!(board(&mut with, &profiles, unit, walking.hp, fv, ifv.hp));
        let armed = profiles.part(Part::Gunner(fv, unit)).unwrap();
        let hull = if ifv.hits_air() && !armed.hits_air() {
            Part::AirHull(fv)
        } else {
            Part::Hull(fv)
        };
        let mut beside = army.clone();
        beside.remove(Part::Plain(fv), ifv, ifv.hp);
        beside.add_part(hull, profiles.part(hull).unwrap(), ifv.hp, 100);
        beside.remove(Part::Plain(unit), walking, walking.hp);
        beside.add_part(Part::Plain(unit), walking, walking.hp, 40);
        let current = edge(&beside, enemy, &profiles);
        assert!(gains(edge(&with, enemy, &profiles) - current, current));
        assert!(aboard(&army, enemy, &profiles, unit, walking.hp, fv, ifv.hp).is_some());
        let bare = force(&interner, &profiles, &[("HTNK", 1), ("FV", 1)]);
        assert!(would_board(&bare, enemy, &profiles, fv, unit));
    }
    let bare = force(&interner, &profiles, &[("HTNK", 1), ("FV", 1)]);
    assert!(would_board(&bare, &tanks, &profiles, fv, shk));
    assert!(would_board(&bare, &infantry, &profiles, fv, seal));
    assert_eq!(
        boarding_crew(
            &force(&interner, &profiles, &[("HTNK", 1)]),
            &tanks,
            &profiles,
            fv,
            &[(gi, 200), (ggi, 400), (shk, 500)],
        ),
        vec![(gi, 200), (ggi, 400), (shk, 500)]
    );
    // A Battle Fortress is no gunner's seat: a Guardian GI fires out of it.
    let fortress = force(&interner, &profiles, &[("BFRT", 1)]);
    assert!(would_board(&fortress, &tanks, &profiles, id("BFRT"), ggi));
}

/// Up to ten IFVs each may take a gunner; past ten, more than half of them
/// stay empty.
#[test]
fn past_ten_ifvs_more_than_half_stay_empty() {
    assert!(may_crew(1, 0));
    assert!(may_crew(10, 9));
    assert!(may_crew(11, 4));
    assert!(!may_crew(11, 5));
    assert!(!may_crew(12, 5));
    assert!(may_crew(13, 5));
    assert!(!may_crew(13, 6));
    assert!(!may_crew(30, 14));
}

/// The four heavy tanks and the GI of [`home_arena`]'s enemy, far off.
const FAR_TANKS: [(&str, u16, u16); 5] = [
    ("HTNK", 40, 40),
    ("HTNK", 41, 40),
    ("HTNK", 42, 40),
    ("HTNK", 43, 40),
    ("E1", 44, 40),
];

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
    home_arena_vs(SNIPER_RULES, own, &FAR_TANKS)
}

/// [`home_arena`] with the types of `units`, and `enemy` for the enemy's.
fn home_arena_vs(
    units: &str,
    own: &[(&str, u16, u16)],
    enemy: &[(&str, u16, u16)],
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
         [BuildingTypes]\n0=GACNST\n1=GAPILE\n\
         [GACNST]\nStrength=1000\nCost=2500\nConstructionYard=yes\n\
         [GAPILE]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Russians\nTechLevel=1\n{units}"
    )))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(48, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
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
    let state = super::super::CommanderState::default();
    for &(name, x, y) in enemy {
        sim.spawn_object(name, "Americans", x, y, 0, &rules)
            .unwrap();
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
    think_tuned(rules, sim, owner, state, &tuning)
}

/// One think of `owner` with `tuning`: its orders and the state it leaves.
fn think_tuned(
    rules: &RuleSet,
    sim: &crate::sim::world::Simulation,
    owner: InternedId,
    state: &super::super::CommanderState,
    tuning: &crate::rules::vera_ai::BrainTuning,
) -> (
    Vec<Vec<crate::sim::command::CommandEnvelope>>,
    super::super::CommanderState,
) {
    let profiles = Profiles::new(sim.interner(), rules);
    let mut state = state.clone();
    let orders = super::super::think(
        sim,
        rules,
        &profiles,
        tuning,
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

#[test]
fn a_think_mans_an_ifv_with_a_guardian_gi_against_tanks() {
    let units = crew_rules();
    let own = [
        ("FV", 14, 14),
        ("E1", 15, 15),
        ("GGI", 15, 14),
        ("HTNK", 13, 15),
        ("HTNK", 15, 13),
    ];
    let (rules, sim, owner, state, ids) = home_arena_vs(&units, &own, &FAR_TANKS);
    let (_, on) = think_with(&rules, &sim, owner, &state, true);
    assert_eq!(
        on.army
            .boarding
            .iter()
            .map(|(&unit, &(carrier, _))| (unit, carrier))
            .collect::<Vec<_>>(),
        vec![(ids[2], ids[0])],
        "the Guardian GI boards the IFV"
    );
}

/// `ifvs` empty IFVs at home, a Sniper beside each, against heavy tanks: the
/// Snipers a think with `CrewPlan=` boards.
fn snipers_aboard(ifvs: u16) -> usize {
    let mut own = vec![("HTNK", 13, 20), ("HTNK", 15, 20)];
    for index in 0..ifvs {
        own.push(("FV", 12 + index, 14));
        own.push(("SNIPE", 12 + index, 15));
    }
    let (rules, sim, owner, state, _) = home_arena(&own);
    let (_, on) = think_with(&rules, &sim, owner, &state, true);
    on.army.boarding.len()
}

/// With ten IFVs at home and a Sniper beside each, every Sniper boards; with
/// eleven, five do, so that more than half stay empty.
#[test]
fn a_think_leaves_more_than_half_of_eleven_ifvs_empty() {
    assert_eq!(snipers_aboard(10), 10);
    assert_eq!(snipers_aboard(11), 5);
}

/// An empty IFV at home with a Navy SEAL beside it, the enemy known to field
/// GIs: in a think with `CrewPlan=` the SEAL boards, unless an enemy
/// building it can plant C4 on stands in its reach.
#[test]
fn a_seal_with_a_charge_to_plant_mans_no_ifv() {
    let units = crew_rules();
    let own = [("FV", 14, 14), ("GHOST", 15, 15), ("HTNK", 13, 15)];
    let infantry = [
        ("E1", 40, 40),
        ("E1", 41, 40),
        ("E1", 42, 40),
        ("E1", 43, 40),
    ];
    let tuning = crate::rules::vera_ai::BrainTuning {
        fill_carriers: true,
        crew_plan: true,
        multi_tactics: true,
        ..crate::rules::vera_ai::BrainTuning::default()
    };
    let (rules, sim, owner, state, ids) = home_arena_vs(&units, &own, &infantry);
    let (_, on) = think_tuned(&rules, &sim, owner, &state, &tuning);
    assert_eq!(
        on.army.boarding.get(&ids[1]).map(|&(carrier, _)| carrier),
        Some(ids[0]),
        "with no charge to plant the SEAL boards"
    );
    let mut enemy = infantry.to_vec();
    enemy.push(("GACNST", 21, 15));
    let (rules, sim, owner, state, ids) = home_arena_vs(&units, &own, &enemy);
    let (_, on) = think_tuned(&rules, &sim, owner, &state, &tuning);
    assert!(
        !on.army.boarding.contains_key(&ids[1]),
        "the SEAL keeps to its charge: {:?}",
        on.army.boarding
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
/// standing) against six GIs, with `CrewPlan=` set as `crew_plan`, the
/// army's carriers waiting for a gunner of `gunner_seats`, and
/// [`Situation::gunners_full`] as `gunners_full`: the plan's notes.
fn plan_notes(
    own: &[(&str, u16, u16)],
    gunner_seats: &[&str],
    credits: i32,
    crew_plan: bool,
    gunners_full: bool,
) -> Vec<String> {
    use crate::rules::vera_ai::{AiProfile, BrainTuning};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::vera_commander::production::{Factories, Situation, plan};
    // A SEAL as fast as the IFV, whose rifle does more on foot than the
    // IFV's sniper rifle it sets (`IFVMode=5`), which far beats the IFV's
    // own missiles here.
    let mut units = SNIPER_RULES
        .replace("2=TANY\n", "2=TANY\n3=GHOST\n")
        .replace("[HoverMissile]\nDamage=25\n", "[HoverMissile]\nDamage=2\n")
        + "[GHOST]\nStrength=125\nArmor=none\nCost=100\nSpeed=10\nCrushable=yes\nPrimary=BigRifle\nIFVMode=5\n";
    for name in ["SNIPE", "E1", "TANY", "GHOST", "FV", "HTNK"] {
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
            .map(|name| (0, sim.interner().get(name).unwrap()))
            .collect(),
        gunners_full,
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

/// Against infantry a SEAL, as fast as the IFV, does more on foot than as
/// its gunner, so it never boards one: with `CrewPlan=` the factories
/// neither pair a new IFV with it nor build it for an IFV's free seat;
/// without, they do both.
#[test]
fn the_factories_plan_no_crew_that_would_not_board() {
    let joined = |notes: Vec<String>| notes.join(" ");
    // A new IFV, weighed with the crew it would take.
    let tanks = [("HTNK", 12, 12), ("HTNK", 13, 12)];
    let off = joined(plan_notes(&tanks, &[], 20_000, false, false));
    let on = joined(plan_notes(&tanks, &[], 20_000, true, false));
    assert!(off.contains("FV+GHOST"), "{off}");
    assert!(!on.contains("FV+GHOST"), "{on}");
    // An IFV waiting at home for its gunner, the barracks waiting for it.
    let waiting = [("HTNK", 12, 12), ("HTNK", 13, 12), ("FV", 14, 12)];
    let off = joined(plan_notes(&waiting, &["FV"], 500, false, false));
    let on = joined(plan_notes(&waiting, &["FV"], 500, true, false));
    assert!(off.contains("GHOST>FV"), "{off}");
    assert!(!on.contains("GHOST>FV"), "{on}");
}

/// Where one more gunner would leave half of its IFVs or fewer empty past
/// ten, the factories weigh a new IFV empty: they pair it with no gunner.
#[test]
fn past_ten_the_factories_pair_a_new_ifv_with_no_gunner() {
    let joined = |notes: Vec<String>| notes.join(" ");
    let tanks = [("HTNK", 12, 12), ("HTNK", 13, 12)];
    let room = joined(plan_notes(&tanks, &[], 20_000, true, false));
    let full = joined(plan_notes(&tanks, &[], 20_000, true, true));
    assert!(room.contains("FV+E1"), "{room}");
    assert!(!full.contains("FV+"), "{full}");
}

/// The gunners' seats free at home in `ifvs` IFVs, a gunner on its way into
/// the first `boarding` of them and aboard the next `aboard`, as the
/// factories see them ([`super::super::army::free_seats`]), with
/// `CrewPlan=` set as `crew_plan`; and whether a new IFV counts empty
/// ([`super::super::army::FreeSeats::can_crew_new`]).
fn gunner_seats_free(ifvs: u16, boarding: usize, aboard: usize, crew_plan: bool) -> (usize, bool) {
    let own: Vec<(&str, u16, u16)> = (0..ifvs).map(|index| ("FV", 12 + index, 14)).collect();
    let (rules, sim, owner, mut state, ids) = home_arena(&own);
    for (gunner, &ifv) in ids.iter().take(boarding).enumerate() {
        state
            .army
            .boarding
            .insert(1_000_000 + gunner as u64, (ifv, 0));
    }
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view =
        super::super::view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    for unit in &mut view.own {
        if ids[boarding..boarding + aboard].contains(&unit.id) {
            unit.passengers = 1;
        }
    }
    let tuning = crate::rules::vera_ai::BrainTuning {
        fill_carriers: true,
        crew_plan,
        ..crate::rules::vera_ai::BrainTuning::default()
    };
    let seats = super::super::army::free_seats(&view, &profiles, &tuning, &state.army);
    (seats.gunners.len(), !seats.can_crew_new)
}

/// Of eleven empty IFVs at home the factories build gunners for five, so
/// that more than half stay empty; without `CrewPlan=`, for every one; of
/// ten, for each. With nine of ten crewed, or their gunners on the way, a
/// new IFV counts empty, as one more gunner would crew ten of eleven; with
/// four, it counts crewed. Of eleven with three gunners aboard and two on
/// the way, none is left to build for.
#[test]
fn past_ten_the_factories_build_gunners_for_fewer_than_half() {
    assert_eq!(gunner_seats_free(11, 0, 0, true), (5, false));
    assert_eq!(gunner_seats_free(11, 0, 0, false), (11, false));
    assert_eq!(gunner_seats_free(10, 0, 0, true), (10, false));
    assert_eq!(gunner_seats_free(10, 9, 0, true), (1, true));
    assert_eq!(gunner_seats_free(10, 0, 9, true), (1, true));
    assert_eq!(gunner_seats_free(10, 4, 0, true), (6, false));
    assert_eq!(gunner_seats_free(10, 9, 0, false), (1, false));
    assert_eq!(gunner_seats_free(11, 2, 3, true), (0, true));
}

/// `ifvs` empty IFVs at home with a barracks and no infantry: those a think
/// with `CrewPlan=` keeps waiting for a crew.
fn ifvs_waiting(ifvs: u16) -> usize {
    let mut own = vec![("GAPILE", 20, 20)];
    for index in 0..ifvs {
        own.push(("FV", 12 + index, 14));
    }
    let (rules, sim, owner, state, _) = home_arena(&own);
    let (_, on) = think_with(&rules, &sim, owner, &state, true);
    on.army.crew_wait.len()
}

/// With a barracks at home every one of ten empty IFVs waits a while for its
/// crew; of eleven, five do, and the others go with the army.
#[test]
fn past_ten_only_ifvs_with_room_wait_for_a_crew() {
    assert_eq!(ifvs_waiting(10), 10);
    assert_eq!(ifvs_waiting(11), 5);
}

/// Eleven empty IFVs at home and a Sniper beside each of the first five:
/// the Snipers board in a first think. Then heavy tanks worth mending come
/// home with an engineer, and in a second think the engineer stays out, as
/// a sixth crewed IFV would leave fewer than half empty. With four Snipers
/// the engineer boards to mend.
#[test]
fn past_ten_no_repairer_boards_past_the_room() {
    let units = crew_rules();
    let second = |snipers: u16| {
        let mut own = Vec::new();
        for index in 0..11 {
            own.push(("FV", 12 + index, 14));
        }
        for index in 0..snipers {
            own.push(("SNIPE", 12 + index, 15));
        }
        let (rules, sim, owner, state, _) = home_arena_vs(&units, &own, &FAR_TANKS);
        let (_, first) = think_with(&rules, &sim, owner, &state, true);
        assert_eq!(first.army.boarding.len(), usize::from(snipers));
        for index in 0..6 {
            own.push(("HTNK", 13 + index, 20));
        }
        own.push(("ENGINEER", 16, 16));
        let (rules, sim, owner, _, ids) = home_arena_vs(&units, &own, &FAR_TANKS);
        let (_, on) = think_with(&rules, &sim, owner, &first, true);
        on.army.boarding.contains_key(ids.last().unwrap())
    };
    assert!(!second(5), "a sixth crewed IFV of eleven");
    assert!(second(4), "a fifth crewed IFV of eleven");
}

#[test]
fn an_eleventh_ifv_ends_old_waits_for_a_gunner_when_five_are_crewed() {
    use crate::sim::command::Command;
    let mut own: Vec<_> = (0..10).map(|x| ("FV", 12 + x, 15)).collect();
    own.extend((0..5).map(|x| ("SNIPE", 12 + x, 16)));
    let (rules, sim, owner, state, ids) = home_arena_vs(&crew_rules(), &own, &FAR_TANKS);
    let (_, mut first) = think_with(&rules, &sim, owner, &state, true);
    assert_eq!(first.army.boarding.len(), 5);
    for &id in &ids[..10] {
        first.army.crew_wait.insert(id, 0);
    }
    own.extend([("FV", 22, 15), ("GGI", 15, 14)]);
    let (rules, sim, owner, _, ids) = home_arena_vs(&crew_rules(), &own, &[("HTNK", 18, 14)]);
    let tuning = crate::rules::vera_ai::BrainTuning {
        fill_carriers: true,
        deploy_infantry: true,
        crew_plan: true,
        ..Default::default()
    };
    let (orders, _) = think_tuned(&rules, &sim, owner, &first, &tuning);
    assert!(orders.iter().flatten().any(|order| {
        matches!(order.payload, Command::ToggleInfantryDeploy { entity_id } if Some(&entity_id) == ids.last())
    }));
}

#[test]
fn a_repair_seat_does_not_keep_a_guardian_gi_standing_under_fire() {
    use crate::sim::command::Command;
    let mut own = vec![("FV", 14, 14), ("GGI", 15, 14)];
    own.extend((0..6).map(|x| ("HTNK", 13 + x, 20)));
    let (rules, sim, owner, mut state, ids) =
        home_arena_vs(&crew_rules(), &own, &[("HTNK", 18, 14)]);
    state.army.crew_wait.insert(ids[0], 0);
    let tuning = crate::rules::vera_ai::BrainTuning {
        fill_carriers: true,
        deploy_infantry: true,
        crew_plan: true,
        ..Default::default()
    };
    let (orders, next) = think_tuned(&rules, &sim, owner, &state, &tuning);
    assert!(!next.army.boarding.contains_key(&ids[1]));
    assert!(orders.iter().flatten().any(|order| {
        matches!(order.payload, Command::ToggleInfantryDeploy { entity_id } if entity_id == ids[1])
    }));
}

#[test]
fn a_waiting_ifv_only_delays_deployment_for_eligible_crew() {
    use crate::sim::command::Command;

    for (mode, eligible) in [(3, true), (1, false), (0, false), (99, false)] {
        let units = crew_rules()
            .replace("GGI", "RENAMED")
            .replace("IFVMode=3", &format!("IFVMode={mode}"));
        let (rules, sim, owner, mut state, ids) = home_arena_vs(
            &units,
            &[("FV", 14, 14), ("RENAMED", 15, 14)],
            &[("HTNK", 18, 14)],
        );
        state.army.crew_wait.insert(ids[0], 0);
        for crew_plan in [false, true] {
            let tuning = crate::rules::vera_ai::BrainTuning {
                fill_carriers: true,
                deploy_infantry: true,
                crew_plan,
                ..Default::default()
            };
            let (orders, next) = think_tuned(&rules, &sim, owner, &state, &tuning);
            let deploys = orders.iter().flatten().any(|order| {
                matches!(order.payload, Command::ToggleInfantryDeploy { entity_id } if entity_id == ids[1])
            });
            assert_eq!(deploys, !(eligible || (!crew_plan && mode == 1)), "mode {mode}, plan {crew_plan}");
            if crew_plan && eligible {
                assert_eq!(next.army.boarding.get(&ids[1]).map(|b| b.0), Some(ids[0]));
            }
        }
    }
}

#[test]
fn renamed_gunners_obey_transport_limits_and_passenger_filters() {
    for (extra, accepts) in [
        ("SizeLimit=1", false),
        ("SizeLimit=2", false),
        ("SizeLimit=2\nPassengers.BySize=no", true),
        ("SizeLimit=1\nPassengers.BySize=no", false),
        ("SizeLimit=2\nPassengers.BySize=no\nPassengers.Disallowed=MARKSMAN", false),
        ("SizeLimit=2\nPassengers.BySize=no\nPassengers.Allowed=E1", false),
    ] {
        let units = SNIPER_RULES
            .replace("SNIPE", "MARKSMAN")
            .replace("[MARKSMAN]\n", "[MARKSMAN]\nSize=1.25\n")
            .replace("SizeLimit=1", extra);
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&units), &IniFile::empty(),
        ).unwrap();
        assert!(rules.ares_form());
        let mut names = StringInterner::new();
        let [soldier, ifv, _, _] = ["MARKSMAN", "FV", "HTNK", "E1"].map(|id| names.intern(id));
        let profiles = Profiles::new(&names, &rules);
        assert_eq!(profiles.combat_gunner(ifv, soldier), accepts, "{extra}");
        let army = force(&names, &profiles, &[("HTNK", 2), ("FV", 1)]);
        let enemy = force(&names, &profiles, &[("HTNK", 4)]);
        assert_eq!(would_board(&army, &enemy, &profiles, ifv, soldier), accepts, "{extra}");
    }
}

#[test]
fn a_gunner_needs_an_enter_order_and_a_working_elite_weapon() {
    for (infantry, elite, expected) in [
        ("", "AWPE", true),
        ("BalloonHover=yes", "AWPE", false),
        ("", "NoTargets", false),
        ("", "NoDamage", false),
    ] {
        let units = SNIPER_RULES
            .replace("[SNIPE]", &format!("[SNIPE]\n{infantry}"))
            .replace("[FV]", &format!("[FV]\nEliteWeapon6={elite}"))
            .replace("3=HollowPoint", "3=HollowPoint\n4=Zero")
            + "[NoTargets]\nRange=8\nDamage=100\nProjectile=Neither\nWarhead=AP\n\
               [Neither]\nAA=no\nAG=no\n[NoDamage]\nRange=8\nDamage=100\nWarhead=Zero\n\
               [Zero]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n";
        let rules = RuleSet::from_ini(&IniFile::from_str(&units)).unwrap();
        let mut names = StringInterner::new();
        let [rifleman, ifv] = ["SNIPE", "FV"].map(|id| names.intern(id));
        let profiles = Profiles::new(&names, &rules);
        assert_eq!(profiles.combat_gunner(ifv, rifleman), expected, "{infantry} {elite}");
    }
}

#[test]
fn a_renamed_rifleman_needs_a_combat_slot_on_the_actual_carrier() {
    let units = SNIPER_RULES
        .replace("SNIPE", "MARKSMAN")
        .replace("1=HTNK\n", "1=HTNK\n2=OTHER\n")
        + "[OTHER]\nPassengers=1\nGunner=yes\nTurretCount=4\nWeaponCount=6\nWeapon6=Bomb\n\
           [Bomb]\nWarhead=AP\nRange=8\nROF=30\nDamage=200\nSuicide=yes\n";
    let rules = RuleSet::from_ini(&IniFile::from_str(&units)).unwrap();
    let mut names = StringInterner::new();
    let [rifleman, good, bad, _] = ["MARKSMAN", "FV", "OTHER", "HTNK"].map(|id| names.intern(id));
    names.intern("E1");
    let profiles = Profiles::new(&names, &rules);
    let army = force(&names, &profiles, &[("HTNK", 2)]);
    let enemy = force(&names, &profiles, &[("HTNK", 4), ("E1", 2)]);
    let crew = [(rifleman, 600)];
    assert!(profiles.part(Part::Gunner(bad, rifleman)).is_some());
    assert!(!profiles.combat_gunner(bad, rifleman));
    assert!(boarding_crew(&army, &enemy, &profiles, bad, &crew).is_empty());
    assert_eq!(boarding_crew(&army, &enemy, &profiles, good, &crew), crew);
}

#[test]
fn repair_engineer_production_respects_the_current_fleets_crew_limit() {
    use crate::rules::object_type::ObjectCategory;

    let units = crew_rules().replace("[ENGINEER]\n", "[ENGINEER]\nOwner=Russians\nTechLevel=1\n");
    // Five crews fill the allowance for both eleven and twelve IFVs.
    // Building a thirteenth would open a seat, but that seat does not exist yet.
    for (count, snipers, wants_engineer) in [(11, 4, true), (11, 5, false), (12, 5, false)] {
        let mut own: Vec<_> = (0..count).map(|x| ("FV", 12 + x, 14)).collect();
        own.extend((0..snipers).map(|x| ("SNIPE", 12 + x, 15)));
        let (rules, sim, owner, state, _) = home_arena_vs(&units, &own, &FAR_TANKS);
        let (_, first) = think_with(&rules, &sim, owner, &state, true);
        assert_eq!(first.army.boarding.len(), usize::from(snipers));
        own.extend((0..6).map(|x| ("HTNK", 13 + x, 20)));
        own.push(("GAPILE", 10, 6));
        let (rules, mut sim, owner, _, _) = home_arena_vs(&units, &own, &FAR_TANKS);
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.economy_mut().add_credits(5_000);
        let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(&sim, &rules, owner);
        assert!(roster.can_build(&sim, &rules, rules.object("ENGINEER").unwrap()));
        let (_, next) = think_with(&rules, &sim, owner, &first, true);
        let engineer = rules
            .type_array_index(ObjectCategory::Infantry, "ENGINEER")
            .unwrap();
        assert_eq!(next.plan.infantry.contains(&engineer), wants_engineer);
    }
}

#[test]
fn a_held_carrier_accepts_every_assigned_rider_in_the_same_think() {
    use crate::sim::combat::TargetKind;
    use crate::sim::command::Command;
    use crate::sim::mission::MissionType;
    let units = crew_rules().replace("BFRT", "MobilePost");
    let own = [
        ("MobilePost", 14, 14),
        ("GGI", 13, 14),
        ("GGI", 14, 15),
        ("GGI", 15, 14),
    ];
    let (rules, sim, owner, mut state, ids) = home_arena_vs(&units, &own, &FAR_TANKS);
    for &id in &ids[1..] {
        state.army.boarding.insert(id, (ids[0], 0));
    }
    let (orders, _) = think_with(&rules, &sim, owner, &state, true);
    let mut entering = orders.iter().flatten().filter_map(|e| match e.payload {
        Command::MegaMission {
            entity_id,
            mission: MissionType::Enter,
            destination: Some(TargetKind::Entity(to)),
            ..
        } if to == ids[0] => Some(entity_id),
        _ => None,
    }).collect::<Vec<_>>();
    entering.sort_unstable();
    assert_eq!(entering, &ids[1..]);
}

#[test]
fn a_larger_rider_consumes_two_places_before_it_boards() {
    let units = crew_rules().replace("Passengers=5\nSizeLimit=1", "Passengers=3\nSizeLimit=2")
        .replace("[GGI]\n", "[GGI]\nSize=2\n");
    let own = [("BFRT", 14, 14), ("GGI", 13, 14), ("GGI", 14, 15)];
    let (rules, sim, owner, state, ids) = home_arena_vs(&units, &own, &FAR_TANKS);
    let tuning = crate::rules::vera_ai::BrainTuning {
        fill_carriers: true, crew_plan: true, next_gen: true, ..Default::default()
    };
    let (_, next) = think_tuned(&rules, &sim, owner, &state, &tuning);
    assert_eq!(next.army.boarding.values().filter(|&&(to,_)| to == ids[0]).count(),1);
}

#[test]
fn a_home_alarm_cannot_redraft_an_assigned_open_top_crew() {
    let units = crew_rules().replace("BFRT", "MobilePost");
    let own = [("MobilePost", 14, 14), ("GGI", 13, 14), ("GGI", 14, 15)];
    let (rules, sim, owner, mut state, ids) =
        home_arena_vs(&units, &own, &[("HTNK", 18, 14)]);
    for &id in &ids[1..] {
        state.army.boarding.insert(id, (ids[0], 0));
    }
    let tuning = crate::rules::vera_ai::BrainTuning {
        fill_carriers: true,
        crew_plan: true,
        deploy_infantry: true,
        next_gen: true,
        ..Default::default()
    };
    let (_, next) = think_tuned(&rules, &sim, owner, &state, &tuning);
    assert_eq!(next.army.boarding, state.army.boarding);
    let disabled = units.replace("OpenTopped=yes", "OpenTopped=no\nNoManualEnter=yes");
    let (rules, sim, owner, _, _) =
        home_arena_vs(&disabled, &own, &[("HTNK", 18, 14)]);
    let (_, next) = think_tuned(&rules, &sim, owner, &state, &tuning);
    assert!(next.army.boarding.is_empty());
}

#[test]
fn production_fits_a_rider_in_one_legal_remaining_space() {
    use super::super::army::fire_team::Vacancy;
    for (by_size, excluded, fits) in [(true, false, false), (false, false, true), (false, true, false)] {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let allow = if excluded { "Passengers.Disallowed=HeavyRifle" } else { "" };
        let size = if by_size { "yes" } else { "no" };
        let units = crew_rules().replace("BFRT", "Deck").replace("GGI", "HeavyRifle")
            .replace("[HeavyRifle]\n", "[HeavyRifle]\nSize=2\n")
            .replace("Passengers=5\nSizeLimit=1", &format!(
                "Passengers=3\nSizeLimit=2\nPassengers.BySize={size}\n{allow}"));
        let (rules, sim, _, _, _) = home_arena_vs(&units, &[("Deck", 14, 14), ("HeavyRifle", 13, 14)], &FAR_TANKS);
        let profiles = Profiles::new(sim.interner(), &rules);
        let car = sim.interner().get("Deck").unwrap();
        let rider = sim.interner().get("HeavyRifle").unwrap();
        let seat = Vacancy { car, room: 1, need: 0 };
        assert_eq!(seat.fits(&sim, &rules, &profiles, rider), fits, "{by_size} {excluded}");
    }
}

#[test]
fn a_deployable_rifle_squad_keeps_its_aa_carrier_free_unless_the_fit_improves() {
    for (range, damage, expected) in [(5, 25, false), (3, 25, true), (5, 10, true)] {
        let units = SNIPER_RULES.replace("E1", "RENAMED")
            .replace("[RENAMED]", "[RENAMED]\nDeployer=yes\nDeployFire=yes\nUndeployDelay=-1\nSecondary=Nest")
            + &format!("[Nest]\nDamage={damage}\nROF=15\nRange={range}\nProjectile=InvisibleLow\nWarhead=SA\n");
        let rules = RuleSet::from_ini(&IniFile::from_str(&units)).unwrap();
        let mut names = StringInterner::new();
        let [gunner, car] = ["RENAMED", "FV"].map(|id| names.intern(id));
        let profiles = Profiles::new(&names,&rules);
        assert_eq!(profiles.combat_gunner(car,gunner),expected);
    }
}

#[test]
fn an_oversized_mechanic_cannot_reserve_a_car() {
    for (size, allowed) in [(1,true),(2,false)] {
        let units = crew_rules().replace("ENGINEER","TECHNICIAN")
            .replace("[TECHNICIAN]",&format!("[TECHNICIAN]\nSize={size}"));
        let rules = RuleSet::from_ini(&IniFile::from_str(&units)).unwrap();
        let mut names = StringInterner::new();
        let [gunner, car] = ["TECHNICIAN", "FV"].map(|id| names.intern(id));
        let profiles = Profiles::new(&names,&rules);
        assert_eq!(profiles.repairs_in(car,gunner),allowed);
        assert_eq!(profiles.repair_kit().is_some(),allowed);
    }
}

#[test]
fn declining_a_weaker_missile_does_not_send_the_promoted_car_back_to_barracks() {
    let units = crew_rules()
        .replace("Weapon1=HoverMissile", "Weapon1=HoverMissile\nEliteWeapon1=Salvo")
        + "[Salvo]\nDamage=80\nROF=50\nBurst=4\nRange=6\nProjectile=AAHeatSeeker2\nWarhead=HE\n";
    let (rules, mut sim, owner, state, ids) = home_arena_vs(
        &units,
        &[("FV", 14, 10), ("GGI", 14, 11), ("GAPILE", 12, 12)],
        &FAR_TANKS,
    );
    let tuning = crate::rules::vera_ai::BrainTuning {
        fill_carriers: true, crew_plan: true, next_gen: true, ..Default::default()
    };
    sim.entity_mut_for_test(ids[0]).unwrap().veterancy.set_elite();
    let (_, next) = think_tuned(&rules, &sim, owner, &state, &tuning);
    assert!(!next.army.boarding.contains_key(&ids[1]));
    assert!(!next.army.crew_wait.contains_key(&ids[0]));
}

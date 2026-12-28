//! `AirDefense=`'s threat and `TowerCaps=`'s caps, branch by branch.
use super::*;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::commander_state::Remembered;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::world::Simulation;

/// A power plant and a yard; a flak cannon that hits only aircraft, a
/// gattling cannon that hits both, a prism tower (1500, draws 75), a
/// pillbox, a dear cannon that draws no power, a tank bunker and a wall; a
/// jet that reloads at an airfield, a Kirov-like flier, a rocketeer (a
/// jumpjet with a 4-cell gun) and an unarmed flier. Spawned fliers: a
/// Hornet (50) its Carrier (2000) launches three at a time, a missile
/// (unarmed, 50) two launchers fire (2000 for two, and 2400 for two named in
/// lower case), a spawned flier nothing launches, and one whose launcher pays
/// less per spawn than it costs; a launcher with no spawn count.
const RULES: &str = "\
[Countries]
0=Americans
1=Russians
[Americans]
Side=GDI
[Russians]
Side=Nod
[BuildingTypes]
0=YARD
1=POWR
2=FLAK
3=GATL
4=PRISM
5=PILL
6=TBNK
7=WALL
8=BIG
[InfantryTypes]
0=ROCK
[VehicleTypes]
0=CARRIER
1=DRED
2=LAUNCH
3=EMPTY
4=TOY
[AircraftTypes]
0=JET
1=ZEP
2=SPY
3=HORNET
4=DMISL
5=ORPHAN
6=CHEAP
[Warheads]
0=AP
[YARD]
Strength=1000
Cost=2500
ConstructionYard=yes
TechLevel=1
[POWR]
Strength=750
Cost=800
Power=200
TechLevel=1
[FLAK]
Strength=900
Cost=1000
Power=-50
IsBaseDefense=yes
Primary=FlakGun
TechLevel=1
[GATL]
Strength=900
Cost=1000
Power=-50
IsBaseDefense=yes
Primary=FlakGun
Secondary=Gun
TechLevel=1
[PRISM]
Strength=600
Cost=1500
Power=-75
IsBaseDefense=yes
Primary=Gun
TechLevel=1
[PILL]
Strength=400
Cost=500
IsBaseDefense=yes
Primary=Gun
TechLevel=1
[TBNK]
Strength=1000
Cost=400
IsBaseDefense=yes
Bunker=yes
TechLevel=1
[WALL]
Strength=300
Cost=100
IsBaseDefense=yes
Wall=yes
Primary=Gun
TechLevel=1
[BIG]
Strength=1000
Cost=2000
IsBaseDefense=yes
Primary=Gun
TechLevel=1
[ROCK]
Strength=125
Cost=600
JumpJet=yes
Primary=Short
TechLevel=1
[JET]
Strength=150
Cost=1200
Ammo=1
AirportBound=yes
Primary=Gun
TechLevel=1
[ZEP]
Strength=2000
Cost=2000
Speed=5
Primary=Drop
TechLevel=1
[Drop]
Damage=250
ROF=60
Range=1
Projectile=Cannon
Warhead=AP
TechLevel=1
[SPY]
Strength=100
Cost=500
TechLevel=1
[CARRIER]
Primary=LaunchWeapon
Naval=yes
Strength=800
Cost=2000
Spawns=HORNET
SpawnsNumber=3
TechLevel=1
[LaunchWeapon]
Spawner=yes
Range=25
Projectile=Cannon
[DRED]
Primary=LaunchWeapon
Naval=yes
Strength=800
Cost=2000
Spawns=DMISL
SpawnsNumber=2
TechLevel=1
[LAUNCH]
Strength=800
Cost=2400
Spawns=dmisl
SpawnsNumber=2
TechLevel=1
[EMPTY]
Strength=800
Cost=9000
Spawns=HORNET
SpawnsNumber=0
TechLevel=1
[TOY]
Strength=100
Cost=100
Spawns=CHEAP
SpawnsNumber=2
TechLevel=1
[HORNET]
Strength=100
Cost=50
Spawned=yes
Primary=Short
TechLevel=1
[DMISL]
Strength=50
Cost=50
Spawned=yes
MissileSpawn=yes
TechLevel=1
[ORPHAN]
Strength=100
Cost=300
Spawned=yes
Primary=Short
TechLevel=1
[CHEAP]
Strength=100
Cost=300
Spawned=yes
Primary=Short
TechLevel=1
[FlakGun]
Damage=50
ROF=20
Range=8
Projectile=FlakProj
Warhead=AP
[Gun]
Damage=90
ROF=65
Range=6
Projectile=Cannon
Warhead=AP
[Short]
Damage=30
ROF=30
Range=4
Projectile=Cannon
Warhead=AP
[Cannon]
AG=yes
[FlakProj]
AA=yes
AG=no
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

struct Base {
    sim: Simulation,
    rules: RuleSet,
    owner: InternedId,
    enemy: InternedId,
}

/// The Russians (VERA AI, adaptive) with a yard at (6, 6) and a power plant
/// at (10, 6); the Americans are the enemy.
fn base() -> Base {
    base_with_rules(RULES)
}

fn base_with_rules(ini: &str) -> Base {
    let rules = RuleSet::from_ini(&clear_ground_ini(ini)).unwrap();
    let mut sim = rival_arena(&rules, 7);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let enemy = sim.interner().get("Americans").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    }
    sim.spawn_object("YARD", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("POWR", "Russians", 10, 6, 0, &rules)
        .unwrap();
    Base {
        sim,
        rules,
        owner,
        enemy,
    }
}

impl Base {
    fn ty(&self, name: &str) -> &ObjectType {
        self.rules.object(name).unwrap()
    }

    fn spawn(&mut self, name: &str, cell: (u16, u16)) {
        self.sim
            .spawn_object(name, "Russians", cell.0, cell.1, 0, &self.rules)
            .unwrap();
    }

    /// Its commander remembers an enemy `name` at `cell` with `hp`.
    fn remember(&mut self, id: u64, name: &str, cell: (u16, u16), hp: i32) {
        let type_id = self.sim.interner().get(name).unwrap();
        let enemy = self.enemy;
        let commander = self.sim.vera_commander_mut(self.owner).unwrap();
        commander.memory.objects.insert(
            id,
            Remembered {
                owner: enemy,
                type_id,
                cell,
                hp,
                seen: 0,
                building: false,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }

    fn threat(&self) -> AirThreat {
        let memory = &self.sim.houses()[&self.owner]
            .vera_commander()
            .unwrap()
            .memory;
        air_threat(
            self.sim.entities(),
            self.sim.interner(),
            &self.rules,
            self.owner,
            memory,
        )
    }

    fn towers(&self, frame: u32) -> Towers {
        Towers::of_house(
            self.sim.entities(),
            self.sim.interner(),
            self.sim.houses(),
            &self.rules,
            self.owner,
            frame,
        )
    }
}

/// The kinds: a defense that costs 1500 or more and draws power; one that
/// hits aircraft (and the ground too); any other defense; none for a tank
/// bunker, a wall or a building that is no defense.
#[test]
fn towers_are_power_hungry_anti_aircraft_or_other() {
    let base = base();
    let kind = |name| tower(&base.rules, base.ty(name));
    assert_eq!(kind("PRISM"), Some(Tower::Powered));
    assert_eq!(kind("FLAK"), Some(Tower::AntiAir { ground: false }));
    assert_eq!(kind("GATL"), Some(Tower::AntiAir { ground: true }));
    assert_eq!(kind("PILL"), Some(Tower::Other));
    assert_eq!(kind("BIG"), Some(Tower::Other), "dear, but draws no power");
    assert_eq!(kind("TBNK"), None);
    assert_eq!(kind("WALL"), None);
    assert_eq!(kind("POWR"), None);
    assert_eq!(air_reach(&base.rules, base.ty("GATL")), 8);
    assert_eq!(air_reach(&base.rules, base.ty("PILL")), 0);
}

#[test]
fn naval_launchers_warn_before_the_first_missile() {
    let mut b = base_with_rules(&RULES.replace("DRED", "SEA_LAUNCHER"));
    b.remember(1, "SEA_LAUNCHER", (25, 6), 800);
    assert_eq!(b.threat().value, 0);
    b.remember(2, "DMISL", (6, 8), 1000);
    assert!(b.threat().value > 0);
    let memory = &b.sim.houses()[&b.owner].vera_commander().unwrap().memory;
    let own = own_buildings(b.sim.entities(), b.sim.interner(), &b.rules, b.owner);
    assert_eq!(air_threat_of(true, memory, b.sim.interner(), &b.rules, &own).value, 2000);
}

#[test]
fn a_missile_from_another_house_adds_to_the_known_launcher() {
    let mut b = base();
    b.remember(1, "DRED", (25, 6), 800);
    let other = b.sim.intern("Other");
    b.enemy = other;
    b.remember(2, "DMISL", (6, 8), 50);
    let missile = b.threat().value;
    assert!(missile > 0);
    let memory = &b.sim.houses()[&b.owner].vera_commander().unwrap().memory;
    let own = own_buildings(b.sim.entities(), b.sim.interner(), &b.rules, b.owner);
    let threat = air_threat_of(true, memory, b.sim.interner(), &b.rules, &own);
    assert_eq!(threat.value, 2000 + missile);
}

#[test]
fn bomber_warning_leaves_time_to_build_before_weapon_range() {
    let mut b = base_with_rules(&RULES.replace("ZEP", "BOMBER"));
    b.remember(1, "BOMBER", (29, 6), 2000);
    assert_eq!(b.threat().value, 0);
    let memory = &b.sim.houses()[&b.owner].vera_commander().unwrap().memory;
    let own = own_buildings(b.sim.entities(), b.sim.interner(), &b.rules, b.owner);
    assert_eq!(air_threat_of(true, memory, b.sim.interner(), &b.rules, &own).value, 2000);
}

#[test]
fn multiple_heavy_bombers_need_more_than_two_local_defenses() {
    let mut b = base_with_rules(&RULES.replace("ZEP", "BOMBER"));
    let seen = |b: &Base| {
        let memory = &b.sim.houses()[&b.owner].vera_commander().unwrap().memory;
        let own = own_buildings(b.sim.entities(), b.sim.interner(), &b.rules, b.owner);
        air_threat_of(true, memory, b.sim.interner(), &b.rules, &own)
    };
    b.remember(1, "BOMBER", (33, 6), 2000);
    b.spawn("FLAK", (6, 12));
    b.spawn("GATL", (2, 6));
    assert!(seen(&b).covered);
    b.remember(2, "BOMBER", (34, 6), 2000);
    assert!(!seen(&b).covered);
    b.spawn("FLAK", (9, 6));
    assert!(seen(&b).covered);
}

/// A jet that reloads at an airfield threatens within 20 cells of a
/// building; another flier only within its reach (4) and 3 cells; an
/// unarmed one never. Health scales the worth.
#[test]
fn the_air_threat_counts_fliers_by_their_reach() {
    let mut base = base();
    assert_eq!(base.threat(), AirThreat::default());
    // The power plant stands at (10, 6): 15 cells off, the jet counts.
    base.remember(1, "JET", (25, 6), 150);
    assert_eq!(base.threat().value, 1200);
    // A rocketeer 8 cells off waits; 7 cells off threatens.
    base.remember(2, "ROCK", (18, 6), 125);
    assert_eq!(base.threat().value, 1200);
    base.remember(2, "ROCK", (17, 6), 125);
    assert_eq!(base.threat().value, 1800);
    // A Kirov at half health over the yard.
    base.remember(3, "ZEP", (6, 8), 1000);
    assert_eq!(base.threat().value, 2800);
    base.remember(4, "SPY", (6, 7), 100);
    assert_eq!(base.threat().value, 2800);
}

#[test]
fn long_weapon_ranges_and_distant_fliers_do_not_wrap() {
    let ini = RULES
        .replace("Range=4", "Range=50000")
        .replace("Range=8", "Range=50000");
    let mut base = base_with_rules(&ini);
    assert_eq!(air_reach(&base.rules, base.ty("FLAK")), 50_000);
    // The nearest target is the plant at (10, 6). The rocketeer's
    // 50,000 cells plus the three-cell margin include the boundary.
    base.remember(1, "ROCK", (50_013, 6), 125);
    assert_eq!(base.threat().value, 600);
    assert!(!base.threat().covered);
    base.spawn("FLAK", (40, 4));
    base.spawn("FLAK", (40, 8));
    assert!(base.threat().covered);
    base.remember(1, "ROCK", (50_014, 6), 125);
    assert_eq!(base.threat(), AirThreat::default());
    base.remember(1, "ROCK", (u16::MAX, u16::MAX), 125);
    assert_eq!(base.threat(), AirThreat::default());
}

#[test]
fn extreme_raid_and_power_values_stay_bounded() {
    let mut base = base();
    base.raid(i64::MAX, 1);
    let towers = base.towers(1);
    assert_eq!(towers.powered_cap(), POWERED_MOST);
    assert_eq!(towers.other_cap(), OTHER_MOST);
    let mut prism = base.ty("PRISM").clone();
    prism.power = i32::MIN;
    assert!(!towers.power_for(&prism));
}

/// A spawned flier weighs the most its launchers pay per spawn: a Hornet
/// its Carrier's 2000 / 3, a missile 2400 / 2 (names match in any case)
/// over 2000 / 2. A launcher with no spawn count adds nothing. One that
/// nothing launches, or whose launcher pays less per spawn, weighs its own
/// cost, as any other flier does.
#[test]
fn a_spawned_flier_weighs_its_launchers_share() {
    let base = base();
    let worth = |name| flier_worth(&base.rules, base.ty(name));
    assert_eq!(worth("HORNET"), 666);
    assert_eq!(worth("DMISL"), 1200);
    assert_eq!(worth("ORPHAN"), 300);
    assert_eq!(worth("CHEAP"), 300);
    assert_eq!(worth("ZEP"), 2000);
    assert_eq!(worth("SPY"), 500);
}

/// Spawned fliers threaten at their launchers' share: three Hornets over
/// the yard call for two defenses that hit aircraft, not one; a missile,
/// unarmed, within 3 cells of a building, not 4. Health still scales them.
#[test]
fn hornets_and_missiles_threaten_at_their_launchers_share() {
    let mut base = base();
    for id in 1..4 {
        base.remember(id, "HORNET", (6, 8), 100);
    }
    assert_eq!(base.threat().value, 1998);
    assert_eq!(base.towers(0).anti_air_cap(), 2);
    base.remember(3, "HORNET", (6, 8), 50);
    assert_eq!(base.threat().value, 1665);
    // The yard stands at (6, 6).
    base.remember(4, "DMISL", (6, 10), 50);
    assert_eq!(base.threat().value, 1665);
    base.remember(4, "DMISL", (6, 9), 50);
    assert_eq!(base.threat().value, 2865);
    base.remember(5, "DMISL", (6, 9), 50);
    assert_eq!(base.towers(0).anti_air_cap(), 3);
}

/// What the threat hits is covered once two defenses that hit aircraft
/// reach it; one is not enough, nor are two that do not reach it.
#[test]
fn a_threatened_building_is_covered_by_two_anti_aircraft_defenses() {
    let mut base = base();
    base.remember(1, "ZEP", (6, 8), 2000);
    assert!(!base.threat().covered);
    base.spawn("FLAK", (6, 12));
    assert!(!base.threat().covered);
    // 20 cells off: out of its 8-cell reach.
    base.spawn("FLAK", (26, 6));
    assert!(!base.threat().covered);
    base.spawn("GATL", (2, 6));
    assert!(base.threat().covered);
}

impl Base {
    /// Power plants enough for any tower the test spawns.
    fn power(&mut self) {
        for x in [30, 34, 38, 42] {
            self.spawn("POWR", (x, 30));
        }
    }

    fn allows(&self, name: &str, frame: u32) -> bool {
        self.towers(frame).allows(&self.rules, self.ty(name))
    }

    fn raid(&mut self, raid: i64, raid_frame: u32) {
        let army = &mut self.sim.vera_commander_mut(self.owner).unwrap().army;
        army.raid = raid;
        army.raid_frame = raid_frame;
    }
}

/// Defenses that hit aircraft: one per 1500 of the threat, rounded up, at
/// least one and at most four; a gattling cannon counts. None while what
/// the threat hits is covered.
#[test]
fn anti_aircraft_defenses_follow_the_threat_up_to_four() {
    let mut base = base();
    base.power();
    assert_eq!(base.towers(0).anti_air_cap(), 1);
    assert!(base.allows("FLAK", 0), "one with no threat");
    base.spawn("FLAK", (40, 4));
    assert_eq!(base.towers(0).anti_air, 1);
    assert!(!base.allows("FLAK", 0), "only one with no threat");
    // A Kirov (2000) over the yard calls for two.
    base.remember(1, "ZEP", (6, 8), 2000);
    assert_eq!(base.towers(0).anti_air_cap(), 2);
    assert!(base.allows("FLAK", 0));
    base.spawn("GATL", (40, 8));
    assert_eq!(base.towers(0).anti_air, 2, "a gattling cannon counts");
    assert!(!base.allows("FLAK", 0));
    // Two Kirovs and a jet (5200) call for four; five Kirovs, still four.
    base.remember(2, "ZEP", (8, 8), 2000);
    base.remember(3, "JET", (20, 6), 150);
    assert_eq!(base.towers(0).anti_air_cap(), 4);
    for id in 4..7 {
        base.remember(id, "ZEP", (8, 9), 2000);
    }
    assert_eq!(base.towers(0).anti_air_cap(), AIR_MOST);
    base.spawn("FLAK", (40, 12));
    assert!(base.allows("FLAK", 0));
    base.spawn("FLAK", (40, 16));
    assert!(!base.allows("FLAK", 0), "four at most");
    // Under the cap, but covered.
    let mut covered = self::base();
    covered.power();
    covered.remember(1, "ZEP", (6, 8), 2000);
    covered.spawn("FLAK", (6, 12));
    assert!(covered.allows("FLAK", 0));
    covered.spawn("FLAK", (2, 6));
    assert_eq!(covered.towers(0).anti_air_cap(), 2);
    covered.remember(2, "ZEP", (8, 8), 2000);
    assert_eq!(covered.towers(0).anti_air_cap(), 3);
    assert!(covered.allows("FLAK", 0), "a second heavy bomber needs another gun");
    covered.spawn("FLAK", (9, 6));
    assert!(!covered.allows("FLAK", 0), "three guns cover both bombers");
}

/// Power-hungry defenses: one per 5000 of its biggest raid of the last
/// 5400 frames, rounded up, at least one and at most three.
#[test]
fn power_hungry_defenses_follow_the_raid_up_to_three() {
    let mut base = base();
    base.power();
    assert!(base.allows("PRISM", 0), "one with no raid");
    base.spawn("PRISM", (40, 4));
    assert_eq!(base.towers(0).powered, 1);
    assert!(!base.allows("PRISM", 0), "only one with no raid");
    base.raid(8000, 1000);
    assert_eq!(base.towers(1000 + RAID_FRAMES).raid, 8000);
    assert_eq!(base.towers(1000).powered_cap(), 2);
    assert!(base.allows("PRISM", 1000 + RAID_FRAMES));
    assert!(!base.allows("PRISM", 1001 + RAID_FRAMES), "the raid is old");
    base.spawn("PRISM", (40, 8));
    assert!(!base.allows("PRISM", 1000), "8000 calls for two");
    base.raid(40_000, 1000);
    assert_eq!(base.towers(1000).powered_cap(), POWERED_MOST);
    assert!(base.allows("PRISM", 1000));
    base.spawn("PRISM", (40, 12));
    assert!(!base.allows("PRISM", 1000), "three at most");
}

/// Other defenses: one per 3000 of the raid, rounded up, at least two and
/// at most four. A gattling cannon counts among them too, and may go up
/// while either cap has room. Tank bunkers and walls are never capped.
#[test]
fn other_defenses_follow_the_raid_up_to_four() {
    let mut base = base();
    base.power();
    base.spawn("PILL", (40, 4));
    assert!(base.allows("PILL", 0));
    base.spawn("PILL", (40, 8));
    assert_eq!(base.towers(0).other, 2);
    assert!(!base.allows("PILL", 0), "two with no raid");
    base.raid(7000, 0);
    assert_eq!(base.towers(0).other_cap(), 3);
    assert!(base.allows("PILL", 0));
    // The gattling cannon fills the anti-aircraft cap (one) and the third
    // other place.
    assert!(base.allows("GATL", 0));
    base.spawn("GATL", (40, 12));
    assert_eq!(base.towers(0).other, 3);
    assert!(!base.allows("PILL", 0));
    assert!(!base.allows("GATL", 0), "both caps are full");
    assert!(!base.allows("FLAK", 0));
    base.raid(10_000, 0);
    assert!(base.allows("GATL", 0), "the other cap has room");
    assert!(!base.allows("FLAK", 0));
    base.raid(90_000, 0);
    assert_eq!(base.towers(0).other_cap(), OTHER_MOST);
    base.spawn("PILL", (40, 16));
    assert!(!base.allows("PILL", 0), "four at most");
    for x in [44, 48, 52] {
        base.spawn("TBNK", (x, 4));
    }
    assert_eq!(base.towers(0).other, 4);
    assert!(base.allows("TBNK", 0));
    assert!(base.allows("WALL", 0));
}

/// A raid counts for [`RAID_FRAMES`] frames, nothing after.
#[test]
fn a_raid_counts_for_5400_frames() {
    assert_eq!(recent_raid(6000, 100, 100), 6000);
    assert_eq!(recent_raid(6000, 100, 100 + RAID_FRAMES), 6000);
    assert_eq!(recent_raid(6000, 100, 101 + RAID_FRAMES), 0);
    assert_eq!(recent_raid(-5, 100, 100), 0);
}

/// No tower while the power has no room for what it draws.
#[test]
fn towers_wait_for_power() {
    let mut base = base();
    assert_eq!(base.towers(0).spare_power, 200);
    base.raid(20_000, 0);
    base.spawn("PRISM", (14, 14));
    base.spawn("PILL", (14, 18));
    let towers = base.towers(0);
    assert_eq!(towers.spare_power, 125);
    assert!(towers.power_for(base.ty("PRISM")));
    assert!(base.allows("PRISM", 0));
    assert!(base.allows("FLAK", 0));
    base.spawn("PRISM", (18, 14));
    let towers = base.towers(0);
    assert_eq!(towers.spare_power, 50);
    assert!(!towers.power_for(base.ty("PRISM")));
    assert!(!base.allows("PRISM", 0), "under the cap, short of power");
    assert!(base.allows("FLAK", 0));
    base.spawn("FLAK", (18, 18));
    let towers = base.towers(0);
    assert!(!towers.power_for(base.ty("FLAK")));
    assert!(
        !base.allows("GATL", 0),
        "under the other cap, short of power"
    );
    assert!(base.allows("PILL", 0));
}

#[test]
fn powered_tower_must_reach_incoming_siege_but_aa_is_still_available() {
    let rules = RULES.replace("4=TOY", "4=TOY\n5=ARTY")
        + "\n[ARTY]\nStrength=400\nSpeed=6\nPrimary=SiegeGun\n\
           [SiegeGun]\nDamage=100\nROF=100\nRange=12\nProjectile=Cannon\nWarhead=AP\n";
    let mut b = base_with_rules(&rules);
    assert!(b.towers(0).allows(&b.rules, b.ty("PRISM")));
    b.remember(101, "ARTY", (46, 6), 400);
    b.sim.vera_commander_mut(b.owner).unwrap().army.groups.push(
        crate::sim::commander_state::EnemyGroup {
            members: vec![101],
            cell: (46, 6),
            trail: vec![((52, 6), 0)],
            ..Default::default()
        },
    );
    let cap = b.towers(1);
    assert_eq!(cap.incoming_range, 12);
    assert!(!cap.allows(&b.rules, b.ty("PRISM")));
    assert!(cap.allows(&b.rules, b.ty("FLAK")));
    let costly = base_with_rules(&rules.replace("Cost=1000", "Cost=1500"));
    assert!(matches!(tower(&costly.rules, costly.ty("FLAK")), Some(Tower::Powered)));
    assert!(cap.allows(&costly.rules, costly.ty("FLAK")));
    // A later survey that no longer sees the column releases the cap.
    b.sim.vera_commander_mut(b.owner).unwrap().memory.objects.clear();
    assert!(b.towers(2).allows(&b.rules, b.ty("PRISM")));
}

#[test]
fn france_can_build_a_second_cannon_and_keep_power_in_reserve(){
    let b=base_with_rules(&RULES.replace("PRISM","GTGCAN").replace("Power=-75","Power=-100\nRequiredHouses=French").replace("Range=6","Range=15"));
    let mut cap=b.towers(0);
    cap.siege_reserve=true;
    cap.powered=1;
    cap.cannons=1;
    cap.spare_power=199;
    assert!(!cap.allows(&b.rules,b.ty("GTGCAN")));
    cap.spare_power=200;
    assert!(cap.allows(&b.rules,b.ty("GTGCAN")));
    cap.cannons=2;
    assert!(!cap.allows(&b.rules,b.ty("GTGCAN")));
}

#[test]
fn an_asw_aircraft_and_its_ship_do_not_threaten_land(){
    let mut b=base_with_rules(&RULES.replace("[HORNET]","[HORNET]\nLandTargeting=1\nNavalTargeting=2"));
    b.remember(1,"CARRIER",(10,6),800);
    b.remember(2,"HORNET",(6,8),100);
    let memory=&b.sim.houses()[&b.owner].vera_commander().unwrap().memory;
    let own=own_buildings(b.sim.entities(),b.sim.interner(),&b.rules,b.owner);
    assert_eq!(air_threat_of(true,memory,b.sim.interner(),&b.rules,&own).value,0);
}

#[test]
fn a_second_launcher_needs_more_interceptors_even_when_damaged() {
    for (flag, expected) in [("yes", 4), ("no", 0)] {
        let mut b = base_with_rules(
            &RULES
                .replace("DRED", "SEA_LAUNCHER")
                .replace("MissileSpawn=yes", &format!("MissileSpawn={flag}")),
        );
        for id in 1..=2 {
            b.remember(id, "SEA_LAUNCHER", (25, 6), 40);
        }
        let memory = &b.sim.houses()[&b.owner].vera_commander().unwrap().memory;
        let own = own_buildings(b.sim.entities(), b.sim.interner(), &b.rules, b.owner);
        let air = air_threat_of(true, memory, b.sim.interner(), &b.rules, &own);
        assert_eq!(air.salvo, expected);
        let towers = Towers {
            air,
            ..Default::default()
        };
        assert_eq!(towers.anti_air_cap(), expected + 1);
    }
}

#[test]
fn no_salvo_from_a_ship_that_lost_its_launcher() {
    let mut b = base_with_rules(&RULES.replace("Spawner=yes", "Spawner=no"));
    b.remember(1, "DRED", (25, 6), 800);
    let memory = &b.sim.houses()[&b.owner].vera_commander().unwrap().memory;
    let own = own_buildings(b.sim.entities(), b.sim.interner(), &b.rules, b.owner);
    let air = air_threat_of(true, memory, b.sim.interner(), &b.rules, &own);
    assert_eq!((air.salvo, air.value), (0, 0));
}

#[test]
fn missiles_only_increase_cover_where_they_can_reach() {
    let mut b = base_with_rules(&RULES.replace("Range=25", "Range=4"));
    b.spawn("POWR", (40, 6));
    for cell in [(6, 11), (10, 11), (37, 10), (42, 10)] {
        b.spawn("FLAK", cell);
    }
    b.remember(1, "DRED", (5, 6), 40);
    b.remember(2, "DRED", (40, 6), 40);
    let separate = b.towers(0);
    assert_eq!(separate.air.salvo, 4);
    assert!(separate.air.covered);
    assert!(!separate.anti_air_room());
    b.remember(3, "DRED", (4, 6), 40);
    let together = b.towers(0);
    assert_eq!(together.anti_air_cap(), 6);
    assert!(together.anti_air_room());
    let mut power = crate::sim::power_system::PowerState::default();
    power.set_total_output_for_test(50);
    assert!(together.allows_request(&b.rules, b.ty("FLAK"), Some(&power), 0));
    assert!(!b.allows("FLAK", 0), "ordinary slots keep their original cap");
    let guard = b
        .sim
        .spawn_object("FLAK", "Russians", 9, 2, 0, &b.rules)
        .unwrap();
    assert!(!b.towers(0).anti_air_room());
    b.sim
        .entity_mut_for_test(guard)
        .unwrap()
        .set_building_online_for_test(false);
    assert!(b.towers(0).anti_air_room());
}

#[test]
fn launcher_warning_handles_long_ranges_and_excludes_lost_contacts() {
    let mut b = base_with_rules(&RULES.replace("Range=25", "Range=50000"));
    b.remember(1, "DRED", (50016, 6), 300);
    assert_eq!(b.towers(0).air.salvo, 2);
    b.remember(1, "DRED", (50017, 6), 300);
    assert_eq!(b.towers(0).air.salvo, 0);
    b.remember(1, "DRED", (u16::MAX, u16::MAX), 300);
    assert_eq!(b.towers(0).air.salvo, 0);
    b.remember(1, "DRED", (20, 6), 0);
    assert_eq!(b.towers(0).air, AirThreat::default());
    b.remember(1, "DRED", (20, 6), 1);
    b.sim
        .vera_commander_mut(b.owner)
        .unwrap()
        .memory
        .objects
        .get_mut(&1)
        .unwrap()
        .lost = true;
    assert_eq!(b.towers(0).air, AirThreat::default());
}

#[test]
fn working_carriers_and_missile_launchers_have_different_payloads() {
    let mut b = base();
    b.remember(1, "CARRIER", (20, 6), 800);
    let carrier = b.towers(0);
    assert_eq!(carrier.air.value, 2000);
    assert_eq!(carrier.air.salvo, 0);
    let secondary = RULES.replace(
        "[DRED]\nPrimary=LaunchWeapon",
        "[DRED]\nLandTargeting=2\nPrimary=Gun\nSecondary=LaunchWeapon",
    );
    assert!(secondary.contains("Secondary=LaunchWeapon"));
    let mut b = base_with_rules(&secondary);
    b.remember(1, "DRED", (20, 6), 800);
    assert_eq!(b.towers(0).air.salvo, 2);
    for ini in [
        RULES.replace("[DRED]", "[DRED]\nLandTargeting=2"),
        RULES.replace("[DRED]", "[DRED]\nLandTargeting=1"),
        RULES.replace("Spawner=yes", "Spawner=yes\nNeverUse=yes"),
        RULES.replace("Range=25", "Range=0"),
        RULES
            .replace("Spawns=DMISL", "Spawns=TOY")
            .replace("[TOY]", "[TOY]\nMissileSpawn=yes"),
    ] {
        let mut b = base_with_rules(&ini);
        b.remember(1, "DRED", (20, 6), 800);
        assert_eq!(b.towers(0).air, AirThreat::default());
    }
}

#[test]
fn covered_missiles_do_not_hide_a_bomber_wave_or_staffed_power() {
    let mut b = base();
    b.spawn("FLAK", (5, 10));
    b.spawn("FLAK", (10, 10));
    b.remember(1, "DRED", (15, 6), 130);
    assert!(b.towers(0).air.covered);
    b.remember(2, "ZEP", (21, 6), 2000);
    b.remember(3, "ZEP", (22, 6), 2000);
    let mut towers = b.towers(0);
    assert!(!towers.air.covered);
    assert!(towers.air.uncovered_missiles.is_empty());
    towers.spare_power = -100;
    let mut grid = crate::sim::power_system::PowerState::default();
    grid.set_total_output_for_test(50);
    assert!(towers.allows_request(&b.rules, b.ty("FLAK"), Some(&grid), 0));
    grid.set_total_drain_for_test(1);
    assert!(!towers.allows_request(&b.rules, b.ty("FLAK"), Some(&grid), 0));
}

#[test]
fn a_salvo_cannot_spend_unavailable_power() {
    let mut b = base();
    b.remember(1, "DRED", (12, 6), 800);
    let mut grid = crate::sim::power_system::PowerState::default();
    let ok = |grid: &crate::sim::power_system::PowerState| {
        let mut towers = b.towers(0);
        assert_eq!(towers.air.salvo, 2);
        towers.limit_to_grid(grid, 0);
        towers.allows(&b.rules, b.ty("FLAK"))
    };
    grid.set_total_output_for_test(50);
    assert!(ok(&grid));
    grid.set_total_drain_for_test(1);
    assert!(!ok(&grid));
    grid.set_total_output_for_test(200);
    grid.set_has_drained_power_source_for_test(true);
    assert!(!ok(&grid));
    grid.set_has_drained_power_source_for_test(false);
    grid.start_blackout(0, 90);
    assert!(!ok(&grid));
}

#[test]
fn missile_armor_matters_for_existing_cover_and_new_guns() {
    let ini = RULES
        .replace("[DMISL]", "[DMISL]\nArmor=special_2")
        .replace("[FlakGun]", "[FlakGun]\nMinimumRange=2");
    for (verses, covered) in [("100%", true), ("0%", false), ("1%", false)] {
        let mut b = base_with_rules(&ini.replace(
            "100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%",
            &format!("100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,{verses}"),
        ));
        b.spawn("FLAK", (5, 10));
        b.spawn("FLAK", (10, 10));
        b.remember(1, "DRED", (15, 6), 130);
        let t = b.towers(0);
        assert_eq!(t.air.salvo, 2);
        assert_eq!(t.air.covered, covered, "{verses}");
        assert_eq!(
            t.air.can_intercept(&b.rules, b.ty("FLAK")),
            covered,
            "{verses}"
        );
    }
}

#[test]
fn an_extra_interceptor_needs_a_live_request_power_and_compatible_ammo() {
    use crate::sim::base_plan::BasePlanNode;
    use crate::sim::power_system::PowerState;
    let ini=RULES.replace("[Countries]", "[AI]\nAlliedBaseDefenses=FLAK\nSovietBaseDefenses=FLAK\nThirdBaseDefenses=FLAK\n[Countries]")
        .replace("[FLAK]","[FLAK]\nOwner=Americans,Russians\nAntiAirValue=20");
    for compatible in [true, false] {
        let mut b = base_with_rules(&if compatible {
            ini.clone()
        } else {
            ini.replace("Verses=100%,", "Verses=0%,")
        });
        b.spawn("FLAK", (25, 25));
        b.remember(1, "DRED", (15, 6), 1);
        let cap = b.towers(0);
        assert_eq!(cap.anti_air_cap(), 3);
        assert!(cap.anti_air_room());
        // A dual-purpose defense can still use ordinary ground capacity.
        assert!(b.allows("GATL", 0));
        assert!(!b.allows("FLAK", 0));
        let flak = b.rules.building_type_index("FLAK").unwrap();
        let pill = b.rules.building_type_index("PILL").unwrap();
        let house = b.sim.houses.get_mut(&b.owner).unwrap();
        house.base_plan_mut().set_nodes_for_test(
            [flak, pill]
                .map(|type_or_control| BasePlanNode {
                    type_or_control,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                })
                .to_vec(),
        );
        // A generic node has no missile plan and must not take the extra slot.
        assert!(crate::sim::ai_base_defense::capped_defenses_wait(
            &b.sim.substrate.entities,
            &b.sim.interner,
            &b.sim.type_tech_levels,
            &b.sim.houses,
            &b.rules,
            b.owner,
            0
        ));
        let next = |b: &mut Base, power: Option<i32>, requested: bool, blackout: bool| {
            if let Some(output) = power {
                let mut grid = PowerState::default();
                grid.set_total_output_for_test(output);
                if blackout {
                    grid.start_blackout(0, 90);
                }
                *b.sim.power_states.house_mut(b.owner) = grid;
            } else {
                b.sim.power_states.map_mut_for_test().remove(&b.owner);
            }
            b.sim.vera_commander_mut(b.owner).unwrap().wanted_building = requested.then_some(flak);
            crate::sim::ai_base_building::find_node_with(
                &b.sim.substrate,
                &b.sim.interner,
                &b.sim.session,
                &mut b.sim.houses,
                None,
                &b.rules,
                b.owner,
                -1,
                None,
                Some((&b.sim.type_tech_levels, &b.sim.power_states)),
            )
        };
        assert_eq!(next(&mut b, None, true, false), Some(1));
        assert_eq!(next(&mut b, Some(49), true, false), Some(1));
        assert_eq!(next(&mut b, Some(50), true, true), Some(1));
        assert_eq!(next(&mut b, Some(50), false, false), Some(1));
        assert_eq!(
            next(&mut b, Some(50), true, false),
            Some(if compatible { 0 } else { 1 })
        );
    }
}

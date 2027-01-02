//! The anti-aircraft ships and the idle navy's anchorage
//! (`AirGuardShips=`), on a coast: land west of x=30 and east of x=50,
//! water between. No frame is advanced.
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::vera_commander::Dice;
use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
use crate::sim::vera_commander::army::{lead_navy, think};
use crate::sim::vera_commander::model::{Kind, toward};
use crate::sim::vera_commander::view::Remembered;

/// A power plant; an Aegis-like cruiser that hits only aircraft and a
/// destroyer-like ship that hits only the ground; a Kirov-like bomber.
const RULES: &str = "\
[Water]
Float=100%
Amphibious=100%
Foot=0%
Track=0%
[OverlayTypes]
0=PRIZE
1=EMPTY
[PRIZE]
Crate=yes
[EMPTY]
Crate=no
[Countries]
0=Americans
1=Russians
[BuildingTypes]
0=POWR
1=PIER
[PIER]
Naval=yes
Factory=UnitType
Strength=700
[InfantryTypes]
0=RUNNER
1=FORMER
2=SENTRY
[SENTRY]
Strength=100
Speed=5
Locomotor=Walk
Primary=Gun
DetectDisguise=yes
[RUNNER]
Strength=100
Speed=5
Locomotor=Teleport
[FORMER]
Strength=100
Speed=5
Locomotor=Walk
[VehicleTypes]
0=AEGIS
1=DEST
2=HYD
3=TANK
4=DRED
5=FERRY
6=SCOUT
[SCOUT]
Locomotor=Drive
Strength=180
Speed=9
Gunner=yes
Passengers=1
Primary=Gun
[FERRY]
Strength=500
Speed=6
Passengers=5
MovementZone=Amphibious
SpeedType=Amphibious
[DRED]
Strength=800
Naval=yes
Speed=4
Cost=2000
Primary=Siege
[Siege]
Damage=100
ROF=60
Range=20
Projectile=Cannon
Warhead=AP
[HYD]
Strength=400
Cost=600
Speed=8
Naval=yes
MovementZone=Water
SpeedType=Float
Primary=Gun
Secondary=Medusa
[TANK]
Strength=400
Cost=800
Speed=6
Primary=Gun
[AircraftTypes]
0=ZEP
[Warheads]
0=AP
1=FlakWH
[POWR]
Strength=750
Cost=800
[AEGIS]
Strength=800
Armor=heavy
Cost=1000
Speed=6
Naval=yes
MovementZone=Water
SpeedType=Float
Primary=Medusa
[DEST]
Strength=800
Armor=heavy
Cost=1000
Speed=6
Naval=yes
MovementZone=Water
SpeedType=Float
Primary=Gun
[ZEP]
Strength=2000
Armor=heavy
Cost=2000
Speed=2
Primary=Gun
[Medusa]
Damage=60
ROF=20
Range=12
Projectile=FlakProj
Warhead=FlakWH
[Gun]
Damage=90
ROF=65
Range=8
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

const SIZE: u16 = 80;

struct Arena {
    sim: Simulation,
    rules: RuleSet,
    profiles: Profiles,
    enemy: InternedId,
}

fn arena() -> Arena {
    let rules = RuleSet::from_ini(&clear_ground_ini(RULES)).unwrap();
    let mut sim = rival_arena_with_size(&rules, 5, SIZE);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    flood(
        &mut sim,
        &rules,
        SIZE,
        (0..SIZE).flat_map(|y| (30..=50).map(move |x| (x, y))),
    );
    let profiles = Profiles::new(sim.interner(), &rules);
    let enemy = sim.interner().get("Americans").unwrap();
    Arena {
        sim,
        rules,
        profiles,
        enemy,
    }
}

impl Arena {
    fn key(&self, name: &str) -> InternedId {
        self.sim.interner().get(name).unwrap()
    }

    fn own(&self, id: u64, name: &str, kind: Kind, cell: (u16, u16)) -> Own {
        let type_id = self.key(name);
        Own {
            type_id,
            kind,
            hp: self.profiles.get(type_id).unwrap().hp,
            category: if kind.building() {
                EntityCategory::Structure
            } else {
                EntityCategory::Unit
            },
            ..engineer_at(id, cell)
        }
    }

    /// Two power plants on the west shore; two cruisers and five
    /// destroyers out on the water.
    fn view(&self) -> View {
        let mut own = vec![
            self.own(1, "POWR", Kind::Building, (20, 20)),
            self.own(2, "POWR", Kind::Building, (26, 40)),
        ];
        own.push(self.own(3, "AEGIS", Kind::Naval, (46, 16)));
        own.push(self.own(4, "AEGIS", Kind::Naval, (47, 16)));
        for (id, y) in [(5, 38), (6, 39), (7, 40), (8, 41), (9, 42)] {
            own.push(self.own(id, "DEST", Kind::Naval, (44, y)));
        }
        let mut view = huts_view(3000, own, Vec::new());
        view.enemies = vec![self.enemy];
        view.base_center = (20, 20);
        view.map_size = (SIZE, SIZE);
        view
    }

    /// A Kirov of the enemy's last seen at `cell`.
    fn kirov_memory(&self, cell: (u16, u16)) -> Memory {
        let mut memory = Memory::default();
        memory.objects.insert(
            60,
            Remembered {
                owner: self.enemy,
                type_id: self.key("ZEP"),
                cell,
                hp: 2000,
                seen: 2900,
                building: false,
                lost: false,
                cargo: Vec::new(),
            },
        );
        memory
    }

    /// An enemy power plant on the east shore.
    fn remember_plant(&self, memory: &mut Memory) {
        memory.objects.insert(
            70,
            Remembered {
                owner: self.enemy,
                type_id: self.key("POWR"),
                cell: (54, 20),
                hp: 750,
                seen: 2900,
                building: true,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }

    fn guard(
        &self,
        view: &View,
        memory: &Memory,
        tuning: &BrainTuning,
    ) -> (Vec<u64>, Vec<Command>) {
        let naval: Vec<&Own> = view
            .army()
            .filter(|unit| unit.kind == Kind::Naval)
            .collect();
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        let kept = post_air_guard_ships(
            &self.sim,
            view,
            memory,
            &self.profiles,
            tuning,
            &mut ArmyState::default(),
            &mut orders,
            &naval,
            &mut Vec::new(),
        );
        (kept, commands(orders))
    }

    fn think(&self, view: &View, memory: &Memory, tuning: &BrainTuning) -> Vec<Command> {
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        think(
            &self.sim,
            &self.rules,
            view,
            memory,
            &self.profiles,
            tuning,
            &mut ArmyState::default(),
            &mut orders,
            &[],
            &mut Dice::new(1),
            &mut Vec::new(),
        );
        commands(orders)
    }

    /// The water a ship at `from` reaches nearest `cell`.
    fn water(&self, from: (u16, u16), cell: (u16, u16)) -> (u16, u16) {
        reachable_near(&self.sim, MovementZone::Water, from, cell, 14).unwrap()
    }
}

fn commands(orders: Orders) -> Vec<Command> {
    orders
        .into_groups()
        .into_iter()
        .flatten()
        .map(|envelope| envelope.payload)
        .collect()
}

/// The cells `unit` was sent to attack-move to.
fn sent_to(commands: &[Command], unit: u64) -> Vec<(u16, u16)> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::AttackMove {
                entity_id,
                destination: Some(TargetKind::Cell(x, y)),
                ..
            } if *entity_id == unit => Some((*x, *y)),
            _ => None,
        })
        .collect()
}

fn quiet() -> BrainTuning {
    BrainTuning {
        keep_scouting: false,
        search_map: false,
        hunt_exposed: false,
        air_guard_percent: 100,
        ..BrainTuning::default()
    }
}

fn on() -> BrainTuning {
    BrainTuning {
        air_guard_ships: true,
        ..quiet()
    }
}

/// The exact branch: only ships that hit the remembered aircraft are kept,
/// worth their share of them and at most a third of the navy, by the
/// building nearest where it last saw one; with the key off, none.
#[test]
fn a_remembered_kirov_keeps_the_cruisers_by_the_building_it_came_at() {
    let arena = arena();
    let view = arena.view();
    // A Kirov last seen south-east of the second power plant.
    let memory = arena.kirov_memory((30, 50));
    let (kept, commands) = arena.guard(&view, &memory, &on());
    // A Kirov ($2,000) wants both cruisers ($2,000; a third of the $7,000
    // navy is $2,310); the destroyers, nearer the plant, hit no aircraft.
    assert_eq!(kept, vec![3, 4]);
    let post = arena.water((46, 16), (26, 40));
    assert_eq!(sent_to(&commands, 3), vec![post]);
    assert!(distance_sq(post, (26, 40)) <= 6 * 6, "{post:?}");
    for destroyer in 5..=9 {
        assert!(sent_to(&commands, destroyer).is_empty());
    }
    // Off, and on with no aircraft remembered or one remembered far away,
    // no ship is kept.
    for (tuning, memory) in [
        (quiet(), memory.clone()),
        (on(), Memory::default()),
        (on(), arena.kirov_memory((75, 75))),
    ] {
        let (kept, commands) = arena.guard(&view, &memory, &tuning);
        assert!(kept.is_empty(), "{kept:?}");
        assert!(commands.is_empty(), "{commands:?}");
    }
}

/// The exact branch: a navy with nothing to attack waits on the side of
/// its base towards the aircraft it remembers, not at the water nearest
/// the base's middle.
#[test]
fn an_idle_navy_waits_on_the_side_towards_the_threat() {
    let arena = arena();
    let view = arena.view();
    let memory = arena.kirov_memory((30, 50));
    let idle = |tuning: &BrainTuning| {
        let naval: Vec<&Own> = view
            .army()
            .filter(|unit| unit.kind == Kind::Naval)
            .collect();
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        lead_navy(
            &arena.sim,
            &arena.rules,
            &view,
            &memory,
            &arena.profiles,
            tuning,
            &mut ArmyState::default(),
            &mut orders,
            &naval,
            &[],
            &mut Vec::new(),
        );
        sent_to(&commands(orders), 3)
    };
    let middle = arena.water((46, 16), (20, 20));
    let side = arena.water((46, 16), toward((20, 20), (30, 50), 13));
    assert_ne!(middle, side);
    assert_eq!(idle(&quiet()), vec![middle]);
    assert_eq!(idle(&on()), vec![side]);
    // Remembered aircraft within reach take precedence over a closer enemy building.
    let powr = arena.sim.interner().get("POWR").unwrap();
    let near_building = [(99, (25, 20), powr)];
    assert_eq!(
        threat_from(&view, &memory, &arena.profiles, &on(), &near_building),
        Some((30, 50)),
        "remembered aircraft within reach beat a closer enemy building"
    );
    assert_eq!(
        threat_from(
            &view,
            &Memory::default(),
            &arena.profiles,
            &on(),
            &near_building
        ),
        Some((25, 20)),
        "without remembered aircraft, fall back to the nearest enemy building"
    );
}

/// Through a whole think: with the key, the cruisers keep to the water by
/// the plant the Kirov came at while the destroyers attack the enemy plant
/// across the water; without it, all go.
#[test]
fn through_a_think_the_cruisers_stay_home_and_the_destroyers_attack() {
    let arena = arena();
    let view = arena.view();
    let mut memory = arena.kirov_memory((30, 50));
    arena.remember_plant(&mut memory);
    let target = reachable_near(&arena.sim, MovementZone::Water, (44, 40), (54, 20), 6).unwrap();
    let post = arena.water((46, 16), (26, 40));
    let commands = arena.think(&view, &memory, &on());
    for cruiser in [3, 4] {
        assert_eq!(sent_to(&commands, cruiser), vec![post], "{commands:?}");
    }
    for destroyer in 5..=9 {
        assert_eq!(sent_to(&commands, destroyer), vec![target], "{commands:?}");
    }
    let commands = arena.think(&view, &memory, &quiet());
    for ship in 3..=9 {
        assert_eq!(sent_to(&commands, ship), vec![target], "{commands:?}");
    }
}

/// The exact branch: the cruisers it keeps are worth at most a third of
/// its navy. With two destroyers left, a third of the $4,000 navy is
/// $1,320: one cruiser stays for the $2,000 Kirov, not both.
#[test]
fn the_cruisers_kept_are_worth_at_most_a_third_of_the_navy() {
    let arena = arena();
    let mut view = arena.view();
    view.own.retain(|own| own.id < 7);
    let memory = arena.kirov_memory((30, 50));
    let (kept, commands) = arena.guard(&view, &memory, &on());
    assert_eq!(kept, vec![3]);
    assert!(sent_to(&commands, 4).is_empty(), "{commands:?}");
}

/// Through a whole think: with the smaller navy one cruiser keeps to the
/// water by the plant the Kirov came at, and the other goes with the
/// destroyers.
#[test]
fn through_a_think_a_small_navy_keeps_one_cruiser_home() {
    let arena = arena();
    let mut view = arena.view();
    view.own.retain(|own| own.id < 7);
    let mut memory = arena.kirov_memory((30, 50));
    arena.remember_plant(&mut memory);
    let target = reachable_near(&arena.sim, MovementZone::Water, (44, 40), (54, 20), 6).unwrap();
    let post = arena.water((46, 16), (26, 40));
    let commands = arena.think(&view, &memory, &on());
    assert_eq!(sent_to(&commands, 3), vec![post], "{commands:?}");
    for ship in [4, 5, 6] {
        assert_eq!(sent_to(&commands, ship), vec![target], "{commands:?}");
    }
}

#[test]
fn aa_ships_intercept_and_break_off_under_surface_fire() {
    use crate::sim::vera_commander::view::Seen;
    let arena = arena();
    let mut view = arena.view();
    view.own[3] = arena.own(4, "HYD", Kind::Naval, (47, 16));
    let tuning = BrainTuning {
        next_gen: true,
        ..on()
    };
    view.seen.push(Seen {
        id: 60,
        owner: arena.enemy,
        type_id: arena.key("ZEP"),
        kind: Kind::Air,
        cell: (44, 38),
        hp: 1500,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let orders = arena.think(&view, &Memory::default(), &tuning);
    assert!(
        sent_to(&orders, 3)
            .iter()
            .any(|&cell| distance_sq(cell, (44, 38)) <= 144)
    );
    view.seen[0].cell = (44, 22);
    let orders = arena.think(&view, &Memory::default(), &tuning);
    assert!(orders.iter().any(|c| matches!(
        c,
        Command::Attack {
            attacker_id: 3,
            target_id: 60
        }
    )));
    assert!(orders.iter().any(|c| matches!(
        c,
        Command::Attack {
            attacker_id: 4,
            target_id: 60
        }
    )));
    for at in [(45, 19), (52, 16)] {
        view.seen.truncate(1);
        view.seen.push(Seen {
            id: 61,
            owner: arena.enemy,
            type_id: arena.key(if at.0 > 50 { "TANK" } else { "DEST" }),
            kind: if at.0 > 50 {
                Kind::Vehicle
            } else {
                Kind::Naval
            },
            cell: at,
            hp: 800,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
        let orders = arena.think(&view, &Memory::default(), &tuning);
        assert!(
            orders.iter().any(
                |c| matches!(c,Command::Move {entity_id:3,target_rx:x,target_ry:y}
            if (30..=50).contains(x) && distance_sq((*x,*y),at) >= 100)
            ),
            "{orders:?}"
        );
        assert!(
            !orders
                .iter()
                .any(|c| matches!(c, Command::Attack { attacker_id: 3, .. }))
        );
    }

    view.seen.remove(0);
    let hybrid = &view.own[3];
    let mut naval = vec![&view.own[2], hybrid];
    let mut orders = Orders::new(view.owner, 1, view.frame);
    super::super::strikes::screen_air(
        &arena.sim, &view, &arena.profiles, &mut ArmyState::default(), &mut orders, &mut naval,
    );
    assert_eq!(naval.iter().map(|u| u.id).collect::<Vec<_>>(), [4]);
    assert!(orders.into_groups().into_iter().flatten().any(|order| {
        matches!(order.payload, Command::Move { entity_id: 3, .. })
    }));
}

#[test]
fn ships_relieve_a_screen_and_counter_shore_bombardment(){
    use crate::sim::vera_commander::view::Seen;
    let arena=arena();
    let mut v=arena.view();
    v.seen.push(Seen{id:70,owner:arena.enemy,type_id:arena.key("DRED"),kind:Kind::Naval,cell:(37,40),
        hp:800,on_bridge:false,cargo:vec![],invulnerable:false});
    let tuning=BrainTuning{next_gen:true,..on()};
    assert!(crate::sim::vera_commander::army::counterbattery::threatens(&v.seen[0],&v,&arena.profiles));
    for (ty,cell) in [("DRED",(37,40)),("DEST",(45,19))] {
        v.seen[0].type_id=arena.key(ty);
        v.seen[0].cell=cell;
        let commands=arena.think(&v,&Memory::default(),&tuning);
        assert!(commands.iter().any(|c|matches!(c,Command::Attack{attacker_id:5..=9,target_id:70})),"{commands:?}");
    }
}
#[test]
fn coastal_raid_rejects_inland_sites_and_guarded_approaches() {
    use crate::sim::vera_commander::view::Seen;
    let a = arena();
    let mut view = a.view();
    let raid = |v:&View|super::super::coastal_raid(&a.sim,v,&a.profiles,a.profiles.get(a.key("DEST")).unwrap(),Some((42,40)));
    view.seen.push(Seen {id:60,owner:a.enemy,type_id:a.key("POWR"),kind:Kind::Building,
        cell:(65,40),hp:750,on_bridge:false,cargo:vec![],invulnerable:false});
    assert!(raid(&view).is_none());
    view.seen[0].cell=(53,40);
    assert_eq!(raid(&view).unwrap().0,60);
    view.seen.push(Seen {id:61,owner:a.enemy,type_id:a.key("DEST"),kind:Kind::Naval,
        cell:(45,40),hp:800,on_bridge:false,cargo:vec![],invulnerable:false});
    assert!(raid(&view).is_none());
}

/// The post lies around a headland. The straight line to it stays clear of
/// a ship that covers the only channel, so a check along that line sends the
/// guard back under fire each time it has escaped.
#[test]
fn an_air_guard_judges_the_channel_it_sails_not_the_line_to_its_post() {
    use crate::sim::vera_commander::view::Seen;
    let mut arena = arena();
    // Two basins joined only by a channel along the south.
    flood(
        &mut arena.sim,
        &arena.rules,
        SIZE,
        (0..SIZE).flat_map(|y| (28..=60).map(move |x| (x, y)))
            .filter(|&(x, y)| !(40..=44).contains(&x) || y >= 60),
    );
    let mut view = arena.view();
    view.own.retain(|u| u.kind.building());
    let mut ship = arena.own(3, "AEGIS", Kind::Naval, (56, 20));
    ship.mission = Some(crate::rules::mission_data::MissionType::Guard);
    view.own.push(ship);
    view.own.push(arena.own(4, "AEGIS", Kind::Naval, (57, 20)));
    for id in 5..=9 {
        view.own.push(arena.own(id, "DEST", Kind::Naval, (50 + id as u16 - 5, 40)));
    }
    let memory = arena.kirov_memory((20, 24));
    let tuning = BrainTuning { next_gen: true, ..on() };
    let moves = |view: &View| {
        let (kept, commands) = arena.guard(view, &memory, &tuning);
        assert!(!kept.is_empty(), "the ship stays assigned either way");
        commands.iter().any(|c| matches!(c, Command::AttackMove { .. } | Command::Move { .. }))
    };
    assert!(moves(&view));
    view.seen.push(Seen {
        id: 61,
        owner: arena.enemy,
        type_id: arena.key("DEST"),
        kind: Kind::Naval,
        cell: (42, 70),
        hp: 800,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let post = arena.water((56, 20), (20, 20));
    for from in [(56, 20), (57, 20)] {
        assert!(super::super::distance_to_way_sq((42, 70), from, post) > 40 * 40);
    }
    assert!(!moves(&view));
    // A ship that covers neither the channel nor the post is no reason to stay.
    view.seen[0].cell = (58, 4);
    assert!(moves(&view));
}

#[test]
fn a_sailing_ship_can_pick_up_a_water_crate_but_keeps_a_local_fight_or_repair() {
    use super::super::{ATTACK, ENTER, MOVE, LastOrder, MissionType, Seen, cell_key, pickups};
    let a = arena();
    let mut ship = a.own(91,"HYD",Kind::Naval,(39,31));
    let mut run = |kind, distance: u16, mission| {
        ship.mission = Some(mission);
        let mut view = a.view();
        view.seen = vec![Seen { id: 101, type_id: ship.type_id, kind: Kind::Naval,
            owner: view.owner, hp: 200, cell: (39,31+distance), cargo: vec![],
            invulnerable: false, on_bridge: false }];
        let mut state = ArmyState::default();
        let target = if kind == MOVE {cell_key((33,38))} else {101};
        state.orders.insert(ship.id,LastOrder {kind,target,frame:view.frame});
        let mut orders = Orders::new(view.owner,0,view.frame);
        pickups::dispatch_collectors(&a.sim,&view,&a.profiles,&mut state,&mut orders,
            [&ship].into_iter(),&[(33,38)],true)
    };
    assert_eq!(run(ATTACK,24,MissionType::Attack),vec![91]);
    assert!(run(ATTACK,3,MissionType::Attack).is_empty());
    assert!(run(ENTER,24,MissionType::Attack).is_empty());
    assert!(run(MOVE,3,MissionType::AreaGuard).is_empty());
    assert!(run(MOVE,3,MissionType::Move).is_empty());
}

#[test]
fn crate_runs_respect_water_islands_and_passengers() {
    let a = arena();
    let ferry = a.own(90, "FERRY", Kind::Transport, (39, 30));
    let ship = a.own(91, "HYD", Kind::Naval, (39, 31));
    let tank = a.own(92, "TANK", Kind::Vehicle, (24, 30));
    let run = |frame, transport: &Own, cell| {
        let mut view = a.view();
        view.frame = frame;
        let mut orders = Orders::new(view.owner, u64::from(frame), frame);
        let sent = crate::sim::vera_commander::army::pickups::dispatch_collectors(
            &a.sim,
            &view,
            &a.profiles,
            &mut ArmyState::default(),
            &mut orders,
            [transport, &ship, &tank].into_iter(),
            &[cell],
            false,
        );
        if let Some(&id) = sent.first() {
            assert!(
                matches!(commands(orders).as_slice(), [Command::Move{entity_id,target_rx,target_ry}] if *entity_id==id && (*target_rx,*target_ry)==cell)
            );
        }
        sent
    };
    assert_eq!(run(100, &ferry, (40, 30)), vec![90]);
    assert_eq!(run(9000, &ferry, (40, 30)), vec![90]);
    assert_eq!(run(9000, &ferry, (58, 30)), vec![90]);
    assert_eq!(run(100, &ferry, (23, 30)), vec![92]);
    let loaded = Own {
        passengers: 1,
        ..ferry
    };
    assert!(run(100, &loaded, (58, 30)).is_empty());
}

#[test]
fn existing_units_collect_map_crates_even_with_random_crates_disabled() {
    let mut a = arena();
    a.sim.session_mut_for_test().game_options_mut_for_test().crates = false;
    let slot = a.sim.crate_authority_mut_for_test().slot_mut_for_test(0);
    slot.cell_x = 20;
    slot.cell_y = 30;
    let view = a.view();
    let tank = a.own(92, "TANK", Kind::Vehicle, (21, 30));
    let scout = a.own(93, "SCOUT", Kind::Vehicle, (17, 30));
    for (name, at, scout_id, wanted) in [
        ("PRIZE", (21, 30), None, vec![92]),
        ("PRIZE", (21, 30), Some(92), vec![93]),
        ("PRIZE", (26, 30), None, vec![93]),
        ("EMPTY", (21, 30), None, vec![]),
    ] {
        let tank = Own {
            cell: at,
            mission: Some(crate::rules::mission_data::MissionType::Move),
            ..tank.clone()
        };
        a.sim.overlay_cell_mut_for_test(20, 30).overlay_id =
            a.rules.overlay_registry().id_for_name(name);
        let mut orders = Orders::new(view.owner, 100, 100);
        let sent = crate::sim::vera_commander::army::pickups::dispatch_collectors(
            &a.sim,
            &view,
            &a.profiles,
            &mut ArmyState { scout: scout_id, ..Default::default() },
            &mut orders,
            [&tank, &scout].into_iter(),
            &crate::sim::vera_commander::army::pickups::live(&a.sim, &a.rules),
            true,
        );
        assert_eq!(sent, wanted);
    }
}

#[test]
fn crate_runs_request_an_extra_empty_craft_even_just_offshore() {
    let mut a = arena();
    a.sim.session_mut_for_test().game_options_mut_for_test().crates = true;
    let mut view = a.view();
    view.frame = 100;
    view.base_center = (20, 30);
    view.own.push(a.own(99, "PIER", Kind::Building, (32, 32)));
    let slot = a.sim.crate_authority_mut_for_test().slot_mut_for_test(0);
    slot.cell_x = 31;
    slot.cell_y = 30;
    a.sim.overlay_cell_mut_for_test(31, 30).overlay_id =
        a.rules.overlay_registry().id_for_name("PRIZE");
    let wants = |v: &View| {
        crate::sim::vera_commander::army::pickups::wants_boat(
            &a.sim,
            &a.rules,
            v,
            &a.profiles,
            &ArmyState::default(),
        )
    };
    assert!(wants(&view));
    view.own.push(a.own(98, "FERRY", Kind::Transport, (35, 30)));
    assert!(!wants(&view));
    view.own.last_mut().unwrap().passengers = 1;
    assert!(wants(&view));

    // Leave the offshore crate and occupied transport in place.
    a.sim.session_mut_for_test().game_options_mut_for_test().crates = false;
    assert!(!super::super::pickups::wants_boat(
        &a.sim, &a.rules, &view, &a.profiles, &ArmyState::default(),
    ));
    assert_eq!(super::super::pickups::live(&a.sim, &a.rules), [(31, 30)]);
}

#[test]
fn crate_runs_allow_short_detours_from_a_post_or_an_empty_ore_run() {
    use crate::rules::mission_data::MissionType;
    let a = arena();
    let view = a.view();
    for (kind, mission) in [(Kind::Infantry, MissionType::AreaGuard),
                            (Kind::Harvester, MissionType::Harvest)] {
        for (x, expected) in [(22, true), (24,true), (25, false)] {
            let mut state = ArmyState::default();
            if kind == Kind::Infantry {
                state.pickets.push((92, (20, 30)));
            }
            let mut unit = a.own(92, "TANK", kind, (20, 30));
            unit.mission = Some(mission);
            let mut orders = Orders::new(view.owner, 100, 100);
            let sent = crate::sim::vera_commander::army::pickups::dispatch_collectors(
                &a.sim, &view, &a.profiles, &mut state, &mut orders,
                [&unit].into_iter(), &[(x, 30)], false,
            );
            assert_eq!(sent == [92], expected);
        }
    }
}

#[test]
fn remote_crates_prefer_a_teleporter_but_local_units_still_win() {
    let a = arena();
    let view = a.view();
    let runner = a.own(95, "RUNNER", Kind::Infantry, (12, 30));
    let mut first = Orders::new(view.owner, 0, 0);
    crate::sim::vera_commander::army::pickups::dispatch_collectors(
        &a.sim, &view, &a.profiles, &mut ArmyState::default(), &mut first,
        [&runner].into_iter(), &[(13, 30)], false,
    );
    assert!(matches!(commands(first).as_slice(), [Command::Move {
        entity_id: 95, target_rx: 13, target_ry: 30
    }]));
    let walker = a.own(96, "FORMER", Kind::Infantry, (15, 30));
    assert!(a.profiles.get(runner.type_id).unwrap().teleport_move);
    assert!(!a.profiles.get(walker.type_id).unwrap().teleport_move);
    let scout = a.own(93, "SCOUT", Kind::Vehicle, (19, 30));
    assert!(!a.profiles.get(scout.type_id).unwrap().teleport_move, "ordinary scout");
    assert!(crate::sim::vera_commander::army::reach_of(&a.sim, &a.profiles, &runner).is_some(), "runner reach");
    for (cell, winner) in [((26,30),95), ((21,30),93)] {
        let mut orders = Orders::new(view.owner, 0, 0);
        let sent = crate::sim::vera_commander::army::pickups::dispatch_collectors(&a.sim, &view, &a.profiles,
            &mut ArmyState::default(), &mut orders, [&scout, &runner, &walker].into_iter(), &[cell], false);
        assert_eq!(sent, vec![winner]);
    }
}


#[test]
fn a_teleporting_collector_yields_the_crate_until_recovery() {
    use crate::sim::game_entity::GameEntityFixtures;
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
    let mut a = arena();
    let id = a.sim.spawn_object("RUNNER", "Russians", 12, 30, 0, &a.rules).unwrap();
    let view = a.view();
    let runner = a.own(id, "RUNNER", Kind::Infantry, (12, 30));
    let scout = a.own(93, "SCOUT", Kind::Vehicle, (19, 30));
    for (recovering, winner) in [(true, scout.id), (false, runner.id)] {
        let delay = recovering.then(|| TeleportState::for_test(TeleportPhase::ChronoDelay, 12, 30, 60));
        a.sim.entities_mut_for_test().get_mut(id).unwrap().install_teleport_state_for_test(delay);
        let mut orders = Orders::new(view.owner, 0, 0);
        let sent = crate::sim::vera_commander::army::pickups::dispatch_collectors(
            &a.sim, &view, &a.profiles, &mut ArmyState::default(), &mut orders,
            [&scout, &runner].into_iter(), &[(26, 30)], false,
        );
        assert_eq!(sent, vec![winner]);
    }
}

#[test]
fn nearby_bonus_is_a_short_detour_from_a_routine_move() {
    use crate::rules::mission_data::MissionType;
    let a = arena();
    let view = a.view();
    let mut unit = a.own(92, "TANK", Kind::Vehicle, (20, 30));
    unit.mission = Some(MissionType::AttackMove);
    let mut state=ArmyState::default();
    let mut orders=Orders::new(view.owner,100,100);
    let sent=crate::sim::vera_commander::army::pickups::dispatch_collectors(&a.sim,&view,&a.profiles,
        &mut state,&mut orders,[&unit].into_iter(),&[(22,30)],true);
    assert_eq!(sent,vec![92]);
}

#[test]
fn a_stopped_infantry_collector_aims_at_the_live_crate() {
    let a = arena();
    let view = a.view();
    let mut unit = a.own(92, "FORMER", Kind::Infantry, (21, 30));
    unit.mission = Some(crate::rules::mission_data::MissionType::AreaGuard);
    let mut orders = Orders::new(view.owner, 100, 100);
    let mut state = ArmyState::default();
    let sent = crate::sim::vera_commander::army::pickups::dispatch_collectors(
        &a.sim, &view, &a.profiles, &mut state, &mut orders,
        [&unit].into_iter(), &[(20, 30)], true,
    );
    assert_eq!(sent, vec![92]);
    let sent = commands(orders);
    assert!(matches!(sent.as_slice(), [Command::Move {
        entity_id: 92, target_rx: 20, target_ry: 30
    }]), "{sent:?}");
}

#[test]
fn the_last_step_needs_a_valid_speed_row_even_in_a_connected_zone() {
    let mut a = arena();
    let walk = a.own(90, "FORMER", Kind::Infantry, (21, 30));
    let ferry = a.own(91, "FERRY", Kind::Transport, (22, 30));
    let view = a.view();
    let mut orders = Orders::new(view.owner, 100, 100);
    // Keep the same connected zone and remove only the walker's
    // ability to enter the destination terrain.
    let run = |a: &Arena, orders: &mut Orders<'_>| {
        super::super::pickups::dispatch_collectors(
            &a.sim, &view, &a.profiles, &mut ArmyState::default(), orders,
            [&walk, &ferry].into_iter(), &[(20,30)], true,
        )
    };
    assert_eq!(run(&a, &mut orders), vec![90]);
    let mut ground = a.sim.resolved_terrain().unwrap().clone();
    let water = ground.cell(40,30).unwrap().speed_costs;
    ground.cell_mut_for_test(20,30).unwrap().speed_costs = water;
    a.sim.install_resolved_terrain_for_new_map(ground);
    let mut orders = Orders::new(view.owner, 130, 130);
    assert_eq!(run(&a, &mut orders), vec![91]);
}

#[test]
fn an_idle_watcher_can_claim_one_safe_step_without_leaving_the_post() {
    use crate::rules::mission_data::MissionType;
    use crate::sim::vera_commander::army::{pickups, spy_watch};
    let a = arena();
    let mut view = a.view();
    let mut unit = a.own(92, "SENTRY", Kind::Infantry, (21, 30));
    unit.mission = Some(MissionType::AreaGuard);
    view.own.push(unit);
    let watch = spy_watch::Watch { posts: vec![(21, 30)], watchers: vec![92] };
    spy_watch::mark(&mut view, &watch);
    let run = |v: &View, cells: &[(u16,u16)]| {
        let mut orders = Orders::new(v.owner, 100, 100);
        orders.watch = Some(&watch);
        let mut state = ArmyState::default();
        let other = a.own(93, "SENTRY", Kind::Infantry, (24, 30));
        let sent = pickups::dispatch_collectors(&a.sim, v, &a.profiles, &mut state,
            &mut orders, [&other].into_iter(), cells, true);
        spy_watch::post(&a.sim, v, &a.profiles, &mut state, &mut orders, &watch, &mut vec![]);
        (sent, commands(orders))
    };
    let (sent, cmds) = run(&view, &[(20, 30)]);
    assert_eq!(sent, vec![92]);
    assert!(matches!(cmds.as_slice(), [Command::Move { entity_id: 92, target_rx: 20, target_ry: 30 }]));
    assert_eq!(run(&view, &[(19, 30)]).0, vec![93]);
    let mut orders = Orders::new(view.owner, 100, 100);
    orders.watch = Some(&watch);
    let mut state = ArmyState::default();
    let pickup = [(15, 30)];
    assert_eq!(pickups::dispatch_collectors(&a.sim, &view, &a.profiles, &mut state,
        &mut orders, std::iter::empty(), &pickup, true), vec![92]);
    assert!(orders.held(92));
    view.own.last_mut().unwrap().mission = Some(MissionType::Attack);
    assert_eq!(run(&view, &[(20, 30)]).0, vec![93]);
}

#[test]
fn disabling_crates_removes_land_and_island_recruitment_demand() {
    use super::super::pickups;
    let mut a = arena();
    let mut view = a.view();
    view.base_center = (20, 30);
    for (i, x) in [20, 56].into_iter().enumerate() {
        let slot = a.sim.crate_authority_mut_for_test().slot_mut_for_test(i);
        slot.cell_x = x;
        slot.cell_y = 50;
        a.sim.overlay_cell_mut_for_test(x as u16, 50).overlay_id =
            a.rules.overlay_registry().id_for_name("PRIZE");
    }
    for enabled in [true, false] {
        a.sim.session_mut_for_test().game_options_mut_for_test().crates = enabled;
        for blink in [false, true] {
            let wanted = pickups::remote_land(&a.sim, &a.rules, &view, &a.profiles, blink);
            assert_eq!(wanted, if enabled { 1 + usize::from(blink) } else { 0 });
        }
    }
}

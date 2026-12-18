//! The air strikes' lessons (`AirLessons=`): anti-aircraft cover by its
//! reach, splash kept off its own buildings, and the places its strike
//! aircraft were lost. No frame is advanced.
use super::*;
use crate::map::entities::EntityCategory;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::command::Command;
use crate::sim::commander_state::LastOrder;
use crate::sim::vera_commander::Dice;
use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
use crate::sim::vera_commander::view::Remembered;

/// A power plant; a jet that reloads at an airfield and bombs with a
/// one-cell splash; a tank; a missile site whose reach (12 cells) passes
/// the 10 cells strikes counted cover within; a gun site whose cannon
/// reaches as far but whose flak, the weapon that hits aircraft, reaches
/// 6 cells (a Siege Chopper's two weapons).
const RULES: &str = "\
[Countries]
0=Americans
1=Russians
[BuildingTypes]
0=POWR
1=NASAM
2=NAGUN
[VehicleTypes]
0=TANK
[AircraftTypes]
0=JET
[Warheads]
0=HE
1=FlakWH
[POWR]
Strength=750
Cost=800
[NASAM]
Strength=1000
Cost=1000
IsBaseDefense=yes
Primary=RedEye
[NAGUN]
Strength=1000
Cost=1000
IsBaseDefense=yes
Primary=Cannon
Secondary=ShortFlak
[TANK]
Strength=300
Armor=heavy
Cost=900
Speed=6
Primary=Bomb
[JET]
Strength=150
Armor=light
Cost=1200
Speed=14
Ammo=2
AirportBound=yes
Primary=Bomb
[Bomb]
Damage=150
ROF=60
Range=6
Projectile=BombProj
Warhead=HE
[RedEye]
Damage=120
ROF=15
Range=12
Projectile=FlakProj
Warhead=FlakWH
[Cannon]
Damage=120
ROF=15
Range=12
Projectile=BombProj
Warhead=HE
[ShortFlak]
Damage=120
ROF=15
Range=6
Projectile=FlakProj
Warhead=FlakWH
[BombProj]
AG=yes
[FlakProj]
AA=yes
AG=no
[HE]
CellSpread=1
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[FlakWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

struct Arena {
    sim: Simulation,
    rules: RuleSet,
    profiles: Profiles,
    enemy: InternedId,
}

fn arena() -> Arena {
    let rules = RuleSet::from_ini(&clear_ground_ini(RULES)).unwrap();
    let mut sim = rival_arena_with_size(&rules, 5, 96);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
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
            category: match kind {
                Kind::Building => EntityCategory::Structure,
                Kind::Air => EntityCategory::Aircraft,
                _ => EntityCategory::Unit,
            },
            ..engineer_at(id, cell)
        }
    }

    /// Its power plant at (40, 40) and two ready jets at home; an enemy
    /// tank in sight at `tank`.
    fn view(&self, tank: (u16, u16)) -> View {
        let own = vec![
            self.own(1, "POWR", Kind::Building, (40, 40)),
            self.own(2, "JET", Kind::Air, (12, 12)),
            self.own(3, "JET", Kind::Air, (13, 12)),
        ];
        let mut view = huts_view(3000, own, Vec::new());
        view.enemies = vec![self.enemy];
        view.base_center = (12, 12);
        view.map_size = (96, 96);
        view.seen.push(Seen {
            id: 20,
            owner: self.enemy,
            type_id: self.key("TANK"),
            kind: Kind::Vehicle,
            cell: tank,
            hp: 300,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
        view
    }

    fn remember(&self, memory: &mut Memory, id: u64, name: &str, cell: (u16, u16)) {
        let type_id = self.key(name);
        memory.objects.insert(
            id,
            Remembered {
                owner: self.enemy,
                type_id,
                cell,
                hp: self.profiles.get(type_id).unwrap().hp,
                seen: 2900,
                building: name != "TANK",
                lost: false,
                cargo: Vec::new(),
            },
        );
    }

    /// One strike decision: the target the jets were sent at, if any.
    fn strike(
        &self,
        view: &View,
        memory: &Memory,
        tuning: &BrainTuning,
        state: &mut ArmyState,
    ) -> Option<u64> {
        let jets: Vec<&Own> = view.army().filter(|unit| unit.kind == Kind::Air).collect();
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        strike_air(
            &self.sim,
            &self.rules,
            view,
            memory,
            &self.profiles,
            tuning,
            state,
            &mut orders,
            &jets,
            &[],
            None,
            &mut Vec::new(),
        );
        attacked(
            &orders
                .into_groups()
                .into_iter()
                .flatten()
                .map(|e| e.payload)
                .collect::<Vec<_>>(),
        )
    }
}

fn attacked(commands: &[Command]) -> Option<u64> {
    commands.iter().find_map(|command| match command {
        Command::Attack { target_id, .. } => Some(*target_id),
        _ => None,
    })
}

fn on() -> BrainTuning {
    BrainTuning {
        air_lessons: true,
        ..BrainTuning::default()
    }
}

/// A missile site 11 cells from the target covers it by its 12-cell reach:
/// with the key the jets leave the target be; without it they counted cover
/// within 10 cells only and strike. A target a cell from its own power
/// plant, under the bomb's splash: with the key they leave it be.
#[test]
fn strikes_weigh_cover_by_its_reach_and_spare_their_own_buildings() {
    let arena = arena();
    let view = arena.view((60, 30));
    let mut memory = Memory::default();
    arena.remember(&mut memory, 30, "NASAM", (60, 41));
    let off = BrainTuning::default();
    assert_eq!(
        arena.strike(&view, &memory, &off, &mut ArmyState::default()),
        Some(20)
    );
    assert_eq!(
        arena.strike(&view, &memory, &on(), &mut ArmyState::default()),
        None
    );
    // 14 cells away the site does not reach: the strike goes.
    let mut far = Memory::default();
    arena.remember(&mut far, 30, "NASAM", (60, 44));
    assert_eq!(
        arena.strike(&view, &far, &on(), &mut ArmyState::default()),
        Some(20)
    );

    let by_plant = arena.view((41, 40));
    let empty = Memory::default();
    assert_eq!(
        arena.strike(&by_plant, &empty, &off, &mut ArmyState::default()),
        Some(20)
    );
    assert_eq!(
        arena.strike(&by_plant, &empty, &on(), &mut ArmyState::default()),
        None
    );
}

/// The reach of what hits aircraft is that of its weapons that hit them:
/// the gun site's cannon reaches 12 cells, its flak 6.
#[test]
fn only_weapons_that_hit_aircraft_give_their_air_reach() {
    let arena = arena();
    let profile = |name: &str| arena.profiles.get(arena.key(name)).unwrap();
    assert_eq!(
        (profile("NAGUN").range, profile("NAGUN").air_range),
        (12, 6)
    );
    assert_eq!(
        (profile("NASAM").range, profile("NASAM").air_range),
        (12, 12)
    );
    assert_eq!((profile("JET").range, profile("JET").air_range), (6, 0));
}

/// A gun site 11 cells from the target does not cover it: its cannon
/// reaches that far, its flak does not. 9 cells away, within the fixed 10,
/// it does.
#[test]
fn strikes_weigh_cover_by_the_reach_of_what_hits_aircraft() {
    let arena = arena();
    let view = arena.view((60, 30));
    let mut memory = Memory::default();
    arena.remember(&mut memory, 30, "NAGUN", (60, 41));
    assert_eq!(
        arena.strike(&view, &memory, &on(), &mut ArmyState::default()),
        Some(20)
    );
    let mut near = Memory::default();
    arena.remember(&mut near, 30, "NAGUN", (60, 39));
    assert_eq!(
        arena.strike(&view, &near, &on(), &mut ArmyState::default()),
        None
    );
}

/// The exact branches: a jet that is gone, ordered lately to strike a
/// target that still stands away from its base, marks the target's place;
/// a jet still flying, a tank of the attack wave, an old order, a target
/// it destroyed or one in its base mark nothing; nor does anything with
/// the key off. A mark spares targets near it; so does its own building.
#[test]
fn a_jet_lost_over_a_standing_target_marks_its_place() {
    let arena = arena();
    let view = arena.view((60, 30));
    let mut memory = Memory::default();
    arena.remember(&mut memory, 70, "POWR", (60, 60));
    arena.remember(&mut memory, 71, "POWR", (16, 16));
    let order = |kind, frame| LastOrder {
        kind,
        target: 70,
        frame,
    };
    let lost_on = |target: u64, tuning: &BrainTuning| {
        let mut state = ArmyState {
            strike_target: Some(target),
            wave: vec![12],
            ..ArmyState::default()
        };
        // 11: lost strike aircraft; 2: still flying; 12: a tank of the wave;
        // 13: an old strike order; 14: a non-strike attacker (e.g. a ship).
        for (id, kind, frame) in [
            (11, STRIKE_ATTACK, 2900),
            (2, STRIKE_ATTACK, 2900),
            (12, ATTACK, 2900),
            (13, STRIKE_ATTACK, 900),
            (14, ATTACK, 2900),
        ] {
            state.orders.insert(
                id,
                LastOrder {
                    target,
                    ..order(kind, frame)
                },
            );
        }
        note_strike_losses(&view, &memory, tuning, &mut state, &mut Vec::new());
        state.drop_fails
    };
    assert_eq!(lost_on(70, &on()), vec![((60, 60), 3000)]);
    assert!(lost_on(70, &BrainTuning::default()).is_empty());
    // Destroyed: no longer remembered.
    assert!(lost_on(72, &on()).is_empty());
    // In its base.
    assert!(lost_on(71, &on()).is_empty());

    let marks = [(60, 60)];
    assert!(strike_spared(&view, (55, 55), 0, &marks));
    assert!(!strike_spared(&view, (50, 50), 0, &marks));
    assert!(strike_spared(&view, (43, 40), 3, &[]));
    assert!(!strike_spared(&view, (44, 40), 3, &[]));
}

/// Through a whole think: a jet lost over the enemy plant marks it, and
/// the next strike leaves the tank beside the plant be; without the key it
/// strikes the tank.
#[test]
fn through_a_think_a_lost_jet_keeps_the_next_strike_away() {
    let arena = arena();
    let view = arena.view((62, 60));
    let mut memory = Memory::default();
    arena.remember(&mut memory, 70, "POWR", (60, 60));
    let think_with = |tuning: &BrainTuning| {
        let mut state = ArmyState {
            strike_target: Some(70),
            ..ArmyState::default()
        };
        state.orders.insert(
            11,
            LastOrder {
                kind: STRIKE_ATTACK,
                target: 70,
                frame: 2900,
            },
        );
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        think(
            &arena.sim,
            &arena.rules,
            &view,
            &memory,
            &arena.profiles,
            tuning,
            &mut state,
            &mut orders,
            &[],
            &mut Dice::new(1),
            &mut Vec::new(),
        );
        let commands: Vec<Command> = orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect();
        (state.drop_fails, attacked(&commands))
    };
    let quiet = BrainTuning {
        keep_scouting: false,
        search_map: false,
        hunt_exposed: false,
        ..BrainTuning::default()
    };
    let (marks, struck) = think_with(&BrainTuning {
        air_lessons: true,
        ..quiet.clone()
    });
    assert_eq!(marks, vec![((60, 60), 3000)]);
    assert_eq!(struck, None);
    let (marks, struck) = think_with(&quiet);
    assert!(marks.is_empty());
    assert_eq!(struck, Some(20));
}

/// Through a whole think with the key: a gun site whose cannon, not its
/// flak, reaches the tank 11 cells off leaves the strike to go; a missile
/// site there keeps it home.
#[test]
fn through_a_think_a_gun_site_out_of_flak_reach_lets_the_strike_go() {
    let arena = arena();
    let view = arena.view((60, 30));
    let tuning = BrainTuning {
        keep_scouting: false,
        search_map: false,
        hunt_exposed: false,
        air_lessons: true,
        ..BrainTuning::default()
    };
    let struck = |site: &str| {
        let mut memory = Memory::default();
        arena.remember(&mut memory, 30, site, (60, 41));
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        think(
            &arena.sim,
            &arena.rules,
            &view,
            &memory,
            &arena.profiles,
            &tuning,
            &mut state,
            &mut orders,
            &[],
            &mut Dice::new(1),
            &mut Vec::new(),
        );
        let commands: Vec<Command> = orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect();
        attacked(&commands)
    };
    assert_eq!(struck("NAGUN"), Some(20));
    assert_eq!(struck("NASAM"), None);
}

/// The least share of the cover's fire (`AirPercent=`) at which its jets
/// strike the tank, if any below a million.
fn least_air_percent(strikes: impl Fn(i32) -> bool) -> Option<i32> {
    let (mut low, mut high) = (1, 1_000_000);
    if !strikes(high) {
        return None;
    }
    while low < high {
        let middle = low + (high - low) / 2;
        if strikes(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Some(low)
}

/// A mark far from the target, where a drop failed or a jet was lost.
fn marked() -> ArmyState {
    ArmyState {
        drop_fails: vec![((90, 90), 2900)],
        ..ArmyState::default()
    }
}

/// The exact branches: while it holds a mark, even one far from the
/// target, its strikes need odds better by a step a mark (twice the share
/// of the cover's fire with one), and go only with every jet ready; with
/// the key off a mark changes neither.
#[test]
fn a_mark_asks_better_odds_and_every_jet() {
    let arena = arena();
    let view = arena.view((60, 30));
    let mut memory = Memory::default();
    arena.remember(&mut memory, 30, "NASAM", (60, 38));
    let least = |tuning: &BrainTuning, state: fn() -> ArmyState| {
        least_air_percent(|air_percent| {
            let tuning = BrainTuning {
                air_percent,
                ..tuning.clone()
            };
            arena
                .strike(&view, &memory, &tuning, &mut state())
                .is_some()
        })
        .unwrap()
    };
    let plain = least(&on(), ArmyState::default);
    assert!(plain > 1, "{plain}");
    let with_mark = least(&on(), marked);
    assert!(
        with_mark == 2 * plain || with_mark == 2 * plain - 1,
        "{plain} {with_mark}"
    );
    let off = BrainTuning::default();
    assert_eq!(least(&off, marked), least(&off, ArmyState::default));

    // A third jet still in the air: two of three ready strike without a
    // mark; with one they wait for it.
    let mut view = arena.view((60, 30));
    view.own.push(Own {
        airborne: true,
        ..arena.own(4, "JET", Kind::Air, (30, 30))
    });
    let empty = Memory::default();
    assert_eq!(
        arena.strike(&view, &empty, &on(), &mut ArmyState::default()),
        Some(20)
    );
    assert_eq!(arena.strike(&view, &empty, &on(), &mut marked()), None);
    assert_eq!(arena.strike(&view, &empty, &off, &mut marked()), Some(20));
}

/// Through a whole think: with an old mark far away, a jet still in the
/// air holds the strike back, and cover the jets would brave without a
/// mark holds them back too, until the share of its fire they take on is
/// twice as high.
#[test]
fn through_a_think_a_mark_holds_the_jets_together_and_asks_better_odds() {
    let arena = arena();
    let quiet = BrainTuning {
        keep_scouting: false,
        search_map: false,
        hunt_exposed: false,
        air_lessons: true,
        ..BrainTuning::default()
    };
    let think_with = |view: &View, memory: &Memory, tuning: &BrainTuning, mut state: ArmyState| {
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        think(
            &arena.sim,
            &arena.rules,
            view,
            memory,
            &arena.profiles,
            tuning,
            &mut state,
            &mut orders,
            &[],
            &mut Dice::new(1),
            &mut Vec::new(),
        );
        attacked(
            &orders
                .into_groups()
                .into_iter()
                .flatten()
                .map(|e| e.payload)
                .collect::<Vec<_>>(),
        )
    };
    let mut view = arena.view((60, 30));
    view.own.push(Own {
        airborne: true,
        ..arena.own(4, "JET", Kind::Air, (30, 30))
    });
    let empty = Memory::default();
    assert_eq!(
        think_with(&view, &empty, &quiet, ArmyState::default()),
        Some(20)
    );
    assert_eq!(think_with(&view, &empty, &quiet, marked()), None);

    let view = arena.view((60, 30));
    let mut memory = Memory::default();
    arena.remember(&mut memory, 30, "NASAM", (60, 38));
    let plain = least_air_percent(|air_percent| {
        let tuning = BrainTuning {
            air_percent,
            ..quiet.clone()
        };
        think_with(&view, &memory, &tuning, ArmyState::default()).is_some()
    })
    .unwrap();
    let at = |air_percent: i32| BrainTuning {
        air_percent,
        ..quiet.clone()
    };
    assert_eq!(think_with(&view, &memory, &at(plain), marked()), None);
    assert_eq!(
        think_with(&view, &memory, &at(2 * plain), marked()),
        Some(20)
    );
}

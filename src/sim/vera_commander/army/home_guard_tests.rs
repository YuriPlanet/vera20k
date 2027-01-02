//! The anti-aircraft guard (`AirGuardPercent=`), from one set of
//! sightings; no frame is advanced.
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::intern::InternedId;
use crate::sim::vera_commander::Dice;
use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
use crate::sim::vera_commander::army::{Mode, think};
use crate::sim::vera_commander::model::Kind;
use crate::sim::vera_commander::view::Remembered;

/// A power plant, flak tracks and tanks; a Kirov-like bomber and a
/// Harrier-like jet that reloads at an airfield.
const RULES: &str = "\
[Countries]
0=Americans
1=Russians
[BuildingTypes]
0=POWR
[VehicleTypes]
0=HTNK
1=HTK
[AircraftTypes]
0=ZEP
1=JET
[Warheads]
0=AP
1=FlakWH
2=BlimpHE
[POWR]
Strength=750
Cost=800
[HTNK]
Strength=400
Armor=heavy
Cost=900
Speed=6
Primary=120mm
[HTK]
Strength=180
Armor=heavy
Cost=500
Speed=8
Primary=FlakTrackAAGun
[ZEP]
Strength=2000
Armor=heavy
Cost=2000
Speed=2
Primary=BlimpBomb
[JET]
Strength=150
Armor=light
Cost=1200
Speed=14
Ammo=1
AirportBound=yes
Primary=Maverick
[120mm]
Damage=90
ROF=65
Range=5.75
Projectile=Cannon
Warhead=AP
[FlakTrackAAGun]
Damage=50
ROF=20
Range=8
Projectile=FlakProj
Warhead=FlakWH
[BlimpBomb]
Damage=150
ROF=60
Range=1.5
Projectile=BombProj
Warhead=BlimpHE
[Maverick]
Damage=150
ROF=60
Range=6
Projectile=BombProj
Warhead=BlimpHE
[Cannon]
AG=yes
[FlakProj]
AA=yes
AG=no
[BombProj]
AG=yes
[AP]
Verses=25%,25%,15%,75%,100%,100%,65%,45%,60%,60%,100%
[FlakWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[BlimpHE]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

struct Arena {
    sim: Simulation,
    rules: crate::rules::ruleset::RuleSet,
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
            category: if kind.building() {
                EntityCategory::Structure
            } else {
                EntityCategory::Unit
            },
            ..engineer_at(id, cell)
        }
    }

    fn view(&self, frame: u32, own: Vec<Own>) -> View {
        let mut view = huts_view(frame, own, Vec::new());
        view.enemies = vec![self.enemy];
        view.base_center = (20, 20);
        view.map_size = (96, 96);
        view
    }

    /// A jet of the enemy's last seen at `cell`.
    fn jet_memory(&self, cell: (u16, u16)) -> Memory {
        let mut memory = Memory::default();
        memory.objects.insert(
            60,
            Remembered {
                owner: self.enemy,
                type_id: self.key("JET"),
                cell,
                hp: 150,
                seen: 2900,
                building: false,
                lost: false,
                cargo: Vec::new(),
            },
        );
        memory
    }

    /// One air guard pass; the units it keeps and its orders.
    fn guard(
        &self,
        view: &View,
        memory: &Memory,
        tuning: &BrainTuning,
        state: &mut ArmyState,
    ) -> (Vec<u64>, Vec<Command>) {
        let land: Vec<&Own> = view.army().collect();
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        let kept = post_air_guard(
            &self.sim,
            view,
            memory,
            &self.profiles,
            tuning,
            state,
            &mut orders,
            &land,
            &[],
            &mut Vec::new(),
        );
        (kept, commands(orders))
    }

    /// One army think; its orders.
    fn think(
        &self,
        view: &View,
        memory: &Memory,
        tuning: &BrainTuning,
        state: &mut ArmyState,
    ) -> Vec<Command> {
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        think(
            &self.sim,
            &self.rules,
            view,
            memory,
            &self.profiles,
            tuning,
            state,
            &mut orders,
            &[],
            &mut Dice::new(1),
            &mut Vec::new(),
        );
        commands(orders)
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

/// The cell `unit` was sent to attack-move to, if it was.
fn sent_to(commands: &[Command], unit: u64) -> Option<(u16, u16)> {
    commands.iter().find_map(|command| match command {
        Command::AttackMove {
            entity_id,
            destination: Some(TargetKind::Cell(x, y)),
            ..
        } if *entity_id == unit => Some((*x, *y)),
        _ => None,
    })
}

fn quiet() -> BrainTuning {
    BrainTuning {
        keep_scouting: false,
        search_map: false,
        hunt_exposed: false,
        ..BrainTuning::default()
    }
}

/// Two power plants, three flak tracks and five tanks far from both.
fn base(arena: &Arena) -> Vec<Own> {
    let mut own = vec![
        arena.own(1, "POWR", Kind::Building, (20, 20)),
        arena.own(2, "POWR", Kind::Building, (30, 26)),
    ];
    for (id, x) in [(3, 40), (4, 41), (5, 42)] {
        own.push(arena.own(id, "HTK", Kind::Vehicle, (x, 40)));
    }
    for (id, x) in [(6, 40), (7, 41), (8, 42), (9, 43), (10, 44)] {
        own.push(arena.own(id, "HTNK", Kind::Vehicle, (x, 41)));
    }
    own
}

#[test]
fn remembered_strike_jets_keep_flak_by_the_building_they_hit() {
    let arena = arena();
    let view = arena.view(3000, base(&arena));
    // A jet last seen leaving the second power plant.
    let memory = arena.jet_memory((31, 28));
    let tuning = BrainTuning {
        air_guard_percent: 100,
        ..quiet()
    };
    let (kept, commands) = arena.guard(&view, &memory, &tuning, &mut ArmyState::default());
    // Flak worth a jet ($1200): three flak tracks, the tanks go on.
    assert_eq!(kept, vec![3, 4, 5]);
    assert_eq!(sent_to(&commands, 3), Some((30, 26)));

    // Through a think, they stay out of the army: their one order is to
    // their post.
    let commands = arena.think(&view, &memory, &tuning, &mut ArmyState::default());
    for flak in [3, 4, 5] {
        assert_eq!(sent_to(&commands, flak), Some((30, 26)));
        let orders = commands
            .iter()
            .filter(|command| match command {
                Command::AttackMove { entity_id, .. } | Command::Move { entity_id, .. } => {
                    *entity_id == flak
                }
                _ => false,
            })
            .count();
        assert_eq!(orders, 1, "flak {flak}: {commands:?}");
    }

    // Flak tracks out with an attack stay with it; the one at home is kept.
    let mut attacking = ArmyState {
        mode: Mode::Advance,
        wave: vec![3, 4],
        ..ArmyState::default()
    };
    assert_eq!(
        arena.guard(&view, &memory, &tuning, &mut attacking).0,
        vec![5]
    );
    // A jet it last saw far from its base keeps none; one that flew off
    // from where it struck (`lost`) still keeps them.
    let far = arena.jet_memory((80, 80));
    assert!(
        arena
            .guard(&view, &far, &tuning, &mut ArmyState::default())
            .0
            .is_empty()
    );
    let mut lost = memory.clone();
    lost.objects.get_mut(&60).unwrap().lost = true;
    assert_eq!(
        arena
            .guard(&view, &lost, &tuning, &mut ArmyState::default())
            .0,
        vec![3, 4, 5]
    );
}

#[test]
fn without_air_guard_percent_the_flak_stays_with_the_army() {
    let arena = arena();
    let view = arena.view(3000, base(&arena));
    let memory = arena.jet_memory((31, 28));
    let on = BrainTuning {
        air_guard_percent: 100,
        ..quiet()
    };
    // Off (the historical commanders), and on with nothing remembered, no
    // unit is kept and none is sent to a post.
    for (tuning, memory) in [(quiet(), memory.clone()), (on.clone(), Memory::default())] {
        let (kept, commands) = arena.guard(&view, &memory, &tuning, &mut ArmyState::default());
        assert!(kept.is_empty());
        assert!(commands.is_empty(), "{commands:?}");
    }
    // A test opponent that never attacks (`Turtle=`) keeps none either.
    let turtle = BrainTuning { turtle: true, ..on };
    assert!(
        arena
            .guard(&view, &memory, &turtle, &mut ArmyState::default())
            .0
            .is_empty()
    );
    // Off, a think sends the flak tracks nowhere near the power plant.
    let commands = arena.think(&view, &memory, &quiet(), &mut ArmyState::default());
    for flak in [3, 4, 5] {
        assert_ne!(sent_to(&commands, flak), Some((30, 26)));
    }
}

#[test]
fn the_air_guard_takes_at_most_a_third_of_the_army() {
    let arena = arena();
    // Six flak tracks and five tanks: $7,500, a third of it $2,475. Two
    // jets ($2,400) want five flak tracks, which would make $2,500: the
    // fifth stays with the army.
    let mut own = base(&arena);
    own.push(arena.own(11, "HTK", Kind::Vehicle, (43, 40)));
    own.push(arena.own(12, "HTK", Kind::Vehicle, (44, 40)));
    let view = arena.view(3000, own);
    let mut memory = arena.jet_memory((31, 28));
    let second = memory.objects[&60].clone();
    memory.objects.insert(
        61,
        Remembered {
            cell: (29, 27),
            ..second
        },
    );
    let tuning = BrainTuning {
        air_guard_percent: 100,
        ..quiet()
    };
    let (kept, _) = arena.guard(&view, &memory, &tuning, &mut ArmyState::default());
    assert_eq!(kept, vec![3, 4, 5, 11]);
}

#[test]
fn a_remembered_air_raid_assigns_a_post_that_survives_routine_rallying() {
    let arena = arena();
    let view = arena.view(3000, base(&arena));
    let tuning = BrainTuning {
        air_guard_percent: 100,
        next_gen: true,
        ..quiet()
    };
    let mut state = ArmyState::default();
    let (kept, _) = arena.guard(&view, &arena.jet_memory((31, 28)), &tuning, &mut state);
    assert!(!kept.is_empty());
    for id in kept {
        let mut guard = view.unit(id).unwrap().clone();
        guard.cell = (30, 26);
        let assignment = super::super::tasks::current(&state, &guard);
        assert!(assignment.keep_post(&guard, &view, 10));
        assert!(!assignment.keep_post(&guard, &arena.view(3600, vec![]), 10));
    }
}

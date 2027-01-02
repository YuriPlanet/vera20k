//! Decisions from one set of sightings. These tests issue orders without
//! advancing the simulation.
use super::tests::{engineer_at, huts_view};
use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

struct Field {
    rules: RuleSet,
    sim: Simulation,
    profiles: Profiles,
    tuning: BrainTuning,
}

impl Field {
    fn new() -> Self {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
             [Flak]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=AA\n[AA]\nAA=yes\nAG=no\n\
             [Arty]\nDamage=90\nROF=100\nRange=12\nMinimumRange=5\nWarhead=AP\nProjectile=SHELL\n\
             [VehicleTypes]\n0=TANK\n1=SCOUT\n2=MINER\n3=SCHP\n4=ARTYTRUCK\n5=LAUNCHER\n6=SCREEN\n\
             [LAUNCHER]\nStrength=600\nCost=1500\nSpeed=5\nNaval=yes\nMovementZone=Water\nSpeedType=Float\nPrimary=Arty\n\
             [SCREEN]\nStrength=400\nCost=900\nSpeed=6\nNaval=yes\nMovementZone=Water\nSpeedType=Float\nPrimary=Gun\n\
             [ARTYTRUCK]\nStrength=200\nCost=800\nSpeed=5\nPrimary=Arty\n\
             [SCHP]\nStrength=300\nCost=1100\nSpeed=12\nConsideredAircraft=yes\nIsSimpleDeployer=yes\nDeployFire=yes\nPrimary=Gun\nSecondary=Arty\n\
             [TANK]\nCrusher=yes\nStrength=300\nCost=900\nSpeed=7\nPrimary=Gun\n\
             [SCOUT]\nStrength=300\nCost=100\nSpeed=9\nPrimary=Flak\n\
             [MINER]\nStrength=700\nCost=1400\nSpeed=5\nHarvester=yes\nResourceGatherer=yes\n\
             [AircraftTypes]\n0=RAIDER\n[RAIDER]\nAirportBound=yes\nAmmo=1\nSpeed=12\nStrength=180\nPrimary=Gun\n\
             [InfantryTypes]\n0=RIFLE\n1=JET\n[JET]\nStrength=150\nCost=600\nSpeed=8\nConsideredAircraft=yes\nMovementZone=Fly\nCrushable=yes\nPrimary=Gun\n[RIFLE]\nCrushable=yes\nOccupier=yes\nOccupyWeapon=Gun\nStrength=100\nCost=200\nSpeed=5\nPrimary=Gun\n\
             [BuildingTypes]\n0=REF\n1=FACTORY\n2=PLANT\n3=TOWER\n4=SHED\n5=POST\n[POST]\nStrength=500\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=4\n\
             [REF]\nRefinery=yes\nCost=2000\nStrength=1000\n\
             [FACTORY]\nFactory=UnitType\nCost=2000\nStrength=1000\n\
             [PLANT]\nStrength=600\nCost=600\nPower=100\n\
             [TOWER]\nIsBaseDefense=yes\nPowered=yes\nPower=-80\nCost=1000\nStrength=500\nPrimary=Gun\n\
             [SHED]\nCost=100\nStrength=200\n",
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 83, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let profiles = Profiles::new(sim.interner(), &rules);
        let tuning = BrainTuning {
            next_gen: true,
            multi_tactics: true,
            group_forces: true,
            power_targets: true,
            step_cells: 8,
            ..Default::default()
        };
        Self {
            rules,
            sim,
            profiles,
            tuning,
        }
    }

    fn key(&self, name: &str) -> InternedId {
        self.sim.interner().get(name).unwrap()
    }

    fn tank(&self, id: u64) -> Own {
        Own {
            type_id: self.key("TANK"),
            category: crate::map::entities::EntityCategory::Unit,
            kind: Kind::Vehicle,
            hp: 300,
            ..engineer_at(id, (10, 10))
        }
    }

    fn enemy(&self, id: u64, name: &str, cell: (u16, u16), hp: i32) -> Seen {
        let type_id = self.key(name);
        Seen {
            id,
            owner: self.key("Russians"),
            type_id,
            kind: self.profiles.get(type_id).unwrap().kind,
            cell,
            hp,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        }
    }

    fn memory(&self, seen: &[Seen]) -> Memory {
        let mut view = huts_view(1000, Vec::new(), Vec::new());
        view.seen = seen.to_vec();
        view.enemies = seen.iter().map(|e| e.owner).collect();
        let mut memory = Memory::default();
        view.remember(&mut memory);
        memory
    }

    fn pick(&self, memory: &Memory, ids: &[u64], lean: u32) -> Target {
        let sites: Vec<_> = ids
            .iter()
            .map(|&id| {
                let o = &memory.objects[&id];
                (id, o.cell, o.type_id)
            })
            .collect();
        let tank = self.tank(1);
        let bands = bands(&self.sim, &self.profiles, &[&tank]);
        choose_target(
            &self.sim,
            &self.rules,
            memory,
            &self.profiles,
            &self.tuning,
            Approach::Develop,
            &sites,
            &bands,
            &[],
            900,
            &[],
            &[],
            &[],
            1000,
            lean,
        )
        .unwrap()
    }

    /// The first sighting is the objective. Run the entire advance decision,
    /// including the movement orders that could override individual attacks.
    fn advance(&self, seen: Vec<Seen>) -> ArmyState {
        let (view, mut state) = self.wave(seen);
        self.decide(&view, &mut state);
        state
    }

    fn wave(&self, seen: Vec<Seen>) -> (View, ArmyState) {
        let mut view = huts_view(1000, (1..=6).map(|id| self.tank(id)).collect(), Vec::new());
        let target = &seen[0];
        let state = ArmyState {
            mode: Mode::Advance,
            mode_frame: 800,
            step: (15, 10),
            step_frame: 990,
            rally: (8, 10),
            wave: (1..=6).collect(),
            target: Some(target.id),
            target_cell: target.cell,
            progress_frame: 990,
            progress_distance: 6,
            ..Default::default()
        };
        view.owner = self.key("Americans");
        view.enemies = vec![target.owner];
        view.seen = seen;
        (view, state)
    }

    fn decide(&self, view: &View, state: &mut ArmyState) -> Orders<'static> {
        let orders = self.issue_orders(view, state);
        assert_eq!(state.mode, Mode::Advance);
        orders
    }

    fn issue_orders(&self, view: &View, state: &mut ArmyState) -> Orders<'static> {
        let target = &view.seen[0];
        let sites = [(target.id, target.cell, target.type_id)];
        let mut orders = Orders::new(view.owner, u64::from(view.frame), view.frame);
        let units: Vec<_> = view.own.iter().collect();
        let (walkers, fliers): (Vec<_>, Vec<_>) =
            units.iter().copied().partition(|unit| unit.kind != Kind::Air);
        let bands = bands(&self.sim, &self.profiles, &walkers);
        advance(
            &self.sim,
            &self.rules,
            view,
            &self.memory(&view.seen),
            &self.profiles,
            &self.tuning,
            state,
            &mut orders,
            &units,
            &bands,
            &fliers,
            &sites,
            &[],
            None,
            &mut Vec::new(),
        );
        orders
    }
}

fn shots(state: &ArmyState, id: u64) -> usize {
    state
        .orders
        .values()
        .filter(|o| o.kind == ATTACK && o.target == id)
        .count()
}

#[test]
fn ground_columns_keep_their_sides_within_the_step_leash() {
    let mut f = Field::new();
    f.sim.spawn_object("TANK", "Americans", 12, 16, 0, &f.rules).unwrap();
    let tanks: Vec<_> = (1..=10).rev().map(|id| Own {
        cell: (20, 15 + id as u16), ..f.tank(id)
    }).collect();
    for (leash, width) in [(3, 5), (1, 3), (0, 1)] {
        f.tuning.leash = leash;
        let mut state = ArmyState { step: (28,20), ..Default::default() };
        let mut orders = Orders::new(f.key("Americans"), 1000, 1000);
        staging::column(&f.sim, &f.profiles, &f.tuning, None, &mut state, &mut orders,
            &tanks.iter().collect::<Vec<_>>());
        let goals: BTreeSet<_> = state.orders.values().map(|o| decode_cell_key(o.target)).collect();
        assert_eq!(goals.len(), width);
        assert!(goals.iter().all(|&g| distance_sq(g, state.step) <= leash * leash));
        assert!(decode_cell_key(state.orders[&1].target).1 <= 20);
        assert!(decode_cell_key(state.orders[&10].target).1 >= 20);
    }
}

#[test]
fn deep_diagonal_ranks_stay_out_of_fire_behind_the_column() {
    let f = Field::new();
    let units = (1..=28).map(|id| Own {
        cell: if id <= 14 { (30, 22) } else { (30, 38) },
        ..f.tank(id)
    }).collect();
    let mut view = huts_view(1000, units, vec![]);
    let mut state = ArmyState { step: (38, 38), step_frame: 970, ..Default::default() };
    let mut orders = Orders::new(view.owner, 1, view.frame);
    view.seen.push(f.enemy(50, "TOWER", (39, 39), 500));
    view.seen.push(f.enemy(51, "TOWER", (15, 15), 500));
    assert!(staging::regroup(
        &f.sim, &view, &f.profiles, &mut state, &mut orders,
        &view.army().collect::<Vec<_>>(), (30, 30),
    ));
    assert!(!state.orders.is_empty());
    for order in state.orders.values().filter(|order| order.kind == MOVE) {
        assert!(distance_sq(decode_cell_key(order.target), (15, 15)) > 6 * 6);
    }
}

#[test]
fn a_regrouping_front_waits_instead_of_turning_around() {
    use crate::rules::mission_data::MissionType;
    let f = Field::new();
    let units = (1..=12).map(|id| Own {
        // Tank 12 leads, off to one side and still driving to the old step.
        cell: match id { 12 => (22, 24), 1..=6 => (18, 12), _ => (18, 28) },
        mission: Some(MissionType::Move),
        ..f.tank(id)
    }).collect();
    let mut view = huts_view(1000, units, vec![]);
    view.seen.push(f.enemy(50, "TOWER", (31, 20), 500));
    let mut state = ArmyState { step: (29, 20), step_frame: 970, ..Default::default() };
    state.orders.insert(12, LastOrder { kind: ATTACK_MOVE, target: cell_key((29, 24)), frame: 970 });
    for frame in [1000, 1030, 1060] {
        view.frame = frame;
        let mut orders = Orders::new(view.owner, 1, frame);
        assert!(staging::regroup(
            &f.sim, &view, &f.profiles, &mut state, &mut orders,
            &view.army().collect::<Vec<_>>(), (20, 20),
        ));
        assert_eq!(state.orders[&12].target, cell_key((22, 24)), "frame {frame}");
        assert_eq!(state.orders[&12].frame, 1000);
    }
    assert!(state.orders[&1].kind == MOVE && state.orders[&1].target != cell_key((18, 12)));
}

#[test]
fn stretched_column_regroups_outside_tower_fire_with_a_deadline() {
    let mut f = Field::new();
    f.sim.spawn_object("TANK", "Americans", 12, 16, 0, &f.rules).unwrap();
    for x in [43, 24] {
        f.sim.spawn_object("TANK", "Russians", x, 20, 0, &f.rules).unwrap();
    }
    let units = (1..=12).map(|id| Own {
        cell: if id <= 6 { (20,12) } else { (20,28) }, ..f.tank(id)
    }).collect();
    let mut view = huts_view(1000, units, vec![]);
    view.seen.push(f.enemy(50,"TOWER",(29,20),500));
    let mut state = ArmyState { step: (27,20), step_frame: 970, ..Default::default() };
    let run = |view:&View, state:&mut ArmyState| {
        let mut orders = Orders::new(view.owner,1,view.frame);
        staging::regroup(&f.sim,view,&f.profiles,state,&mut orders,&view.army().collect::<Vec<_>>(),(20,20))
    };
    assert!(run(&view,&mut state));
    for order in state.orders.values() {
        assert!(distance_sq(decode_cell_key(order.target),(29,20)) > 5*5);
    }
    let mut diagonal=ArmyState {step:(28,28),step_frame:970,..Default::default()};
    view.seen[0].cell=(29,29);
    assert!(run(&view,&mut diagonal));
    let goals:BTreeSet<_>=diagonal.orders.values().filter(|o|o.kind==MOVE).map(|o|o.target).collect();
    assert_eq!(goals.len(),12);
    view.seen[0].cell=(29,20);
    view.frame += 180;
    assert!(!run(&view,&mut state));
    assert!(state.assembly.unwrap().released);
    // A later reinforcement cannot restart assembly on the same push.
    state.step_frame = view.frame;
    assert!(!run(&view,&mut state));
    // Independent safety scenarios start at the original time.
    let mut state = ArmyState { step:(27,20), step_frame:970, ..Default::default() };
    view.frame = 1000;
    view.owner = f.key("Americans");
    view.enemies = vec![f.key("Russians")];
    let (_,mut attack) = f.wave(view.seen.clone());
    attack.step = (20,20);
    attack.step_frame = 100;
    attack.wave = (1..=12).collect();
    f.decide(&view, &mut attack);
    assert_eq!(attack.step, (28,20));
    assert!(!attack.orders.is_empty());
    assert!(attack.orders.values().all(|o| o.kind == MOVE && decode_cell_key(o.target).0 <= 20));
    view.seen.push(f.enemy(51, "POST", (23,20), 500));
    assert!(run(&view, &mut state), "empty garrison");
    view.seen[1].cargo.push(f.key("RIFLE"));
    assert!(!run(&view, &mut state), "occupied garrison");
    view.seen.pop();
    view.seen[0].cell = (24,20);
    assert!(!run(&view,&mut state));

    // Only the far tank is a strategic objective. The nearer one covers
    // the assembly point and must prevent the stop order in either mode.
    let mut index = crate::sim::vera_commander::view::FrameWorldIndex::default();
    for grouped in [false, true] {
        index.rebuild(&f.sim, &f.rules, &f.profiles, grouped);
        let survey = View::read_with_index(
            &f.sim, &f.rules, &f.profiles, view.owner, false, false, &index,
        ).unwrap();
        assert_eq!(survey.seen.len(), if grouped { 1 } else { 2 });
        view.seen = vec![f.enemy(50, "TOWER", (29, 20), 500)];
        view.seen.extend(survey.seen);
        view.formation = survey.formation;
        assert!(!run(&view, &mut state));
    }
}

#[test]
fn next_gen_switches_off_bait_but_keeps_an_equally_good_target() {
    let f = Field::new();
    let mut tank = f.tank(1);
    tank.mission = Some(MissionType::Attack);
    let mut state = ArmyState::default();
    let mut contacts = [
        f.enemy(11, "SCOUT", (11, 10), 300),
        f.enemy(12, "TANK", (14, 10), 300),
    ];
    assert_eq!(contacts[0].kind, Kind::Vehicle);
    state.orders.insert(
        1,
        LastOrder {
            kind: ATTACK,
            target: 11,
            frame: 950,
        },
    );
    let mut orders = Orders::new(f.key("Americans"), 1000, 1000);
    objective::engage(
        &f.sim,
        &f.rules,
        &huts_view(1000, vec![], vec![]),
        &f.profiles,
        &mut state,
        &mut orders,
        &[&tank],
        contacts.iter(),
    );
    assert_eq!(state.orders[&1].target, 12);
    contacts[0] = f.enemy(11, "TANK", (11, 10), 300);
    let mut orders = Orders::new(f.key("Americans"), 1045, 1045);
    objective::engage(
        &f.sim,
        &f.rules,
        &huts_view(1000, vec![], vec![]),
        &f.profiles,
        &mut state,
        &mut orders,
        &[&tank],
        contacts.iter(),
    );
    assert_eq!(state.orders[&1].target, 12);
    assert!(orders.groups().is_empty(), "keep the existing order");
}

#[test]
fn next_gen_finishes_the_refinery_and_fights_its_defenders_in_the_same_decision() {
    let f = Field::new();
    let state = f.advance(vec![
        f.enemy(11, "REF", (14, 10), 1),
        f.enemy(12, "TANK", (12, 10), 300),
        f.enemy(13, "TANK", (13, 10), 300),
    ]);
    assert_eq!(shots(&state, 11), 1);
    assert_eq!(shots(&state, 12) + shots(&state, 13), 5);
}

#[test]
fn next_gen_final_group_orders_respect_damage_already_assigned() {
    let f = Field::new();
    let factory = f.enemy(11, "FACTORY", (14, 10), 1000);
    let tower = f.enemy(12, "TOWER", (12, 10), 1);
    // Cover both primary and secondary targets, including a turret that
    // would otherwise be chosen again by the nearest-building fallback.
    for seen in [vec![factory.clone(), tower.clone()], vec![tower, factory]] {
        let state = f.advance(seen);
        assert_eq!(shots(&state, 12), 1);
        assert_eq!(shots(&state, 11), 5);
    }
}

#[test]
fn next_gen_ends_a_pursuit_when_the_leader_waits_for_the_column() {
    let f = Field::new();
    for x in [21, 33] {
        let (mut view, mut state) = f.wave(vec![
            f.enemy(11, "FACTORY", (50, 10), 1000),
            f.enemy(12, "MINER", (x + 5, 10), 700),
        ]);
        state.step = (20, 10);
        view.own[0].cell = (x, 10);
        f.decide(&view, &mut state);
        assert_eq!(state.orders[&1].target, 12);
        // Same unit, new sighting. The other five have yet to catch up.
        view.frame += 30;
        view.own[0].mission = Some(MissionType::Attack);
        view.seen[1].cell.0 += 1;
        let orders = f.decide(&view, &mut state);
        assert_eq!(state.step, (20, 10));
        assert!(
            orders
                .groups()
                .iter()
                .flatten()
                .any(|e| matches!(e.payload, Command::Stop { entity_id: 1 }))
        );
        assert!(!state.orders.contains_key(&1));
    }
}

#[test]
fn escorts_share_fire_with_each_other_and_the_advancing_column() {
    let f = Field::new();
    let launcher = Own { type_id: f.key("ARTYTRUCK"), ..f.tank(1) };
    let mut view = huts_view(1000, vec![launcher, f.tank(2), f.tank(3), f.tank(4)], vec![]);
    view.seen.push(f.enemy(55, "TANK", (13, 10), 1));
    view.seen.push(f.enemy(56, "TANK", (14, 10), 300));
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, view.frame);
    escorts::advance(&f.sim, &view, &f.profiles, &mut state, &mut orders,
        &view.army().collect::<Vec<_>>(), &BTreeMap::from([(1,tactics::Siege::Firing)]), (21, 10));
    assert_eq!(state.orders[&2].target, 55);
    assert_eq!(state.orders[&3].target, 56);
    assert!(!orders.needs_fire(&view.seen[0]));
    assert!(!orders.held(4));
}

#[test]
fn a_threatened_launcher_can_recall_a_marching_escort() {
    let mut f = Field::new();
    f.sim.spawn_object("TANK", "Americans", 26, 20, 0, &f.rules).unwrap();
    let gun = Own { type_id: f.key("ARTYTRUCK"), cell: (20, 20), ..f.tank(1) };
    let escort = Own { cell: (26, 20), mission: Some(MissionType::Move), ..f.tank(2) };
    let mut view = huts_view(1000, vec![gun, escort, f.tank(3)], vec![]);
    let mut state = ArmyState::default();
    state.orders.insert(2, LastOrder { kind: ATTACK_MOVE, target: cell_key((40, 20)), frame: 970 });
    for danger in [false, true] {
        if danger {
            view.seen.push(f.enemy(55, "TANK", (18, 20), 300));
        }
        let mut orders = Orders::new(view.owner, 1, view.frame);
        escorts::advance(&f.sim, &view, &f.profiles, &mut state, &mut orders,
            &view.army().collect::<Vec<_>>(), &BTreeMap::from([(1,tactics::Siege::Firing)]), (40,20));
        assert_eq!(state.orders[&2].kind, if danger { MOVE } else { ATTACK_MOVE });
    }
}

#[test]
fn escorts_stay_with_the_launcher_and_engage_a_rusher() {
    let f = Field::new();
    let truck = Own { type_id: f.key("ARTYTRUCK"), ..f.tank(1) };
    let mut view = huts_view(1000, vec![truck, f.tank(2), f.tank(3), f.tank(4)], vec![]);
    view.seen.push(f.enemy(55, "TOWER", (21,10), 500));
    let mut state = ArmyState::default();
    for rush in [false,true] {
        if rush {
            view.enemies.push(f.key("Russians"));
            view.add_grouped_contact(f.enemy(56, "TANK", (14,10), 300));
            view.own[2].type_id = f.key("SCOUT");
            view.own[3].type_id = f.key("SCOUT");
        }
        let group: Vec<_> = view.army().collect();
        let mut orders = Orders::new(view.owner, 1, 1000);
        let firing = tactics::focus_siege_standoff(&f.sim, &f.rules, &view, &f.profiles, &f.tuning,
            &mut state, &mut orders, &group);
        escorts::advance(&f.sim, &view, &f.profiles, &mut state, &mut orders, &group, &firing, (21, 10));
        orders.attack_move(&mut state, &group, (21,10));
        assert!(orders.held(2) && orders.held(3) && !orders.held(4));
        assert_eq!(state.orders[&4].kind, ATTACK_MOVE);
        if rush { assert_eq!(state.orders[&2].target, 56); }
        else { assert!(!state.orders.contains_key(&2)); }
    }
    for id in 5..11 {
        view.own.push(f.tank(id));
        view.seen.push(f.enemy(60+id,"TANK",(14,10),300));
    }
    let group: Vec<_> = view.army().collect();
    let mut orders = Orders::new(view.owner, 2, 1030);
    escorts::advance(&f.sim,&view,&f.profiles,&mut state,&mut orders,&group, &BTreeMap::from([(1,tactics::Siege::Firing)]), (21, 10));
    assert_eq!((2..11).filter(|&id| orders.held(id)).count(),6);
    // Distant contacts must not change which local attacker gets an escort.
    for id in 100..2100 {
        view.seen.push(f.enemy(id, "TANK", (55, 55), 300));
    }
    let group: Vec<_> = view.army().collect();
    let mut orders = Orders::new(view.owner, 3, 1060);
    escorts::advance(&f.sim, &view, &f.profiles, &mut state, &mut orders, &group, &BTreeMap::from([(1,tactics::Siege::Firing)]), (21, 10));
    assert_eq!(state.orders[&2].target, 56);
    assert_eq!((2..11).filter(|&id| orders.held(id)).count(), 6);
}

#[test]
fn next_gen_siege_choppers_ignore_shielded_targets_and_share_fire() {
    let f = Field::new();
    let mut view = huts_view(
        1000,
        vec![Own {
            type_id: f.key("SCHP"),
            kind: Kind::Air,
            ..f.tank(1)
        }],
        Vec::new(),
    );
    view.owner = f.key("Americans");
    let mut shielded = f.enemy(11, "TOWER", (18, 10), 1);
    shielded.invulnerable = true;
    view.seen.push(shielded);
    let mut state = ArmyState {
        mode: Mode::Advance,
        ..Default::default()
    };
    let mut orders = Orders::new(view.owner, 1000, 1000);
    tactics::manage_siege_choppers(
        &f.sim,
        &view,
        &f.profiles,
        &f.tuning,
        &mut state,
        &mut orders,
        &mut Vec::new(),
    );
    assert!(
        orders.groups().is_empty(),
        "a shield alone cannot trigger deployment"
    );
    view.own[0].deployed = true;
    view.own.push(Own {
        id: 2,
        ..view.own[0].clone()
    });
    view.seen.push(f.enemy(12, "TOWER", (20, 10), 1));
    view.seen.push(f.enemy(13, "FACTORY", (21, 10), 1000));
    let mut orders = Orders::new(view.owner, 1030, 1030);
    view.frame = 1030;
    tactics::manage_siege_choppers(
        &f.sim,
        &view,
        &f.profiles,
        &f.tuning,
        &mut state,
        &mut orders,
        &mut Vec::new(),
    );
    assert_eq!(state.orders[&1].target, 12);
    assert_eq!(state.orders[&2].target, 13);
    assert!(orders.held(1) && orders.held(2));
}

#[test]
fn next_gen_leaves_legacy_commander_orders_unchanged() {
    let mut f = Field::new();
    f.tuning.next_gen = false;
    let state = f.advance(vec![
        f.enemy(11, "REF", (14, 10), 1),
        f.enemy(12, "TANK", (12, 10), 300),
    ]);
    assert_eq!(state.orders.len(), 6);
    assert!(state.orders.values().all(|order| order.kind == ATTACK_MOVE));
}

#[test]
fn a_wounded_tank_can_finish_a_tower_before_a_routine_recall() {
    let mut f = Field::new();
    let id = f.sim.spawn_object("TANK", "Americans", 10, 10, 0, &f.rules).unwrap();
    for (hp, tower_hp, x, age, mode, finish) in [
        (200, 80, 14, 60, Mode::Advance, true),
        (299, 80, 14, 60, Mode::Advance, false),
        (200, 500, 14, 60, Mode::Advance, false),
        (200, 80, 18, 60, Mode::Advance, false),
        (110, 80, 14, 60, Mode::Advance, false),
        (200, 80, 14, 120, Mode::Advance, false),
        (200, 80, 14, 30, Mode::Advance, false),
        (200, 80, 14, 150, Mode::Advance, false),
        (200, 80, 14, 60, Mode::Retreat, false),
    ] {
        let active = if age == 30 { 55 } else { 50 };
        f.sim.entities_mut_for_test().attack_target_mut_for_test(id).unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(active)));
        let tank = Own { hp, mission: Some(MissionType::Attack), ..f.tank(id) };
        let mut view = huts_view(1000, vec![tank], vec![]);
        view.seen.push(f.enemy(50, "TOWER", (x, 10), tower_hp));
        let mut state = ArmyState { mode, ..Default::default() };
        state.orders.insert(id, LastOrder { kind: ATTACK, target: 50, frame: 1000 - age });
        let mut orders = Orders::new(view.owner, 1, 1000);
        let resting = recovery::pull_back(&f.sim, &f.rules, &view, &f.profiles, &mut state, &mut orders);
        if finish {
            assert!(resting.contains(&id), "a committed finisher cannot cover a second alarm");
        }
        orders.attack_move(&mut state, &[&view.own[0]], (3, 3));
        assert_eq!(state.orders[&id].kind == ATTACK, finish, "hp {hp}, target {tower_hp}, age {age}, x {x}");
    }
}

#[test]
fn next_gen_seizes_a_quick_factory_kill_without_redirecting_the_army() {
    let f = Field::new();
    let mut shielded = f.enemy(15, "FACTORY", (11, 10), 1);
    shielded.invulnerable = true;
    let state = f.advance(vec![
        f.enemy(11, "REF", (14, 10), 1000),
        f.enemy(12, "FACTORY", (13, 10), 1),
        f.enemy(13, "TANK", (12, 10), 300),
        f.enemy(14, "FACTORY", (16, 10), 1),
        shielded,
    ]);
    assert_eq!(state.target, Some(11));
    assert_eq!(shots(&state, 12), 1);
    assert_eq!(shots(&state, 13), 5);
}

#[test]
fn next_gen_a_shield_does_not_send_the_wave_across_the_map() {
    let f = Field::new();
    let mut target = f.enemy(11, "FACTORY", (14, 10), 1000);
    target.invulnerable = true;
    let state = f.advance(vec![target, f.enemy(12, "FACTORY", (42, 40), 1)]);
    assert_eq!(state.target, Some(11));
    assert_eq!(state.orders.len(), 6);
    assert!(state.orders.values().all(|order| order.kind == ATTACK_MOVE));
}

#[test]
fn next_gen_does_not_split_a_losing_fight_for_an_unfinished_building() {
    let f = Field::new();
    let site = f.enemy(11, "REF", (14, 10), 300);
    let mut state = ArmyState {
        target: Some(11),
        ..Default::default()
    };
    let mut orders = Orders::new(f.key("Americans"), 1000, 1000);
    let tanks: Vec<_> = (1..=6).map(|id| f.tank(id)).collect();
    let group: Vec<_> = tanks.iter().collect();
    assert_eq!(
        objective::press(
            &f.sim,
            &[site],
            &f.profiles,
            &mut state,
            &mut orders,
            &group,
            90,
            true
        ),
        None
    );
    assert!(orders.groups().is_empty());
    assert!(group.iter().all(|u| !orders.held(u.id)));
}

#[test]
fn next_gen_harmless_scout_and_protected_defense_do_not_derail_a_factory_attack() {
    let f = Field::new();
    let mut tower = f.enemy(13, "TOWER", (12, 10), 500);
    tower.invulnerable = true;
    let state = f.advance(vec![
        f.enemy(11, "FACTORY", (14, 10), 1000),
        f.enemy(12, "SCOUT", (11, 10), 1),
        tower,
    ]);
    assert_eq!(shots(&state, 11), 6);
}

#[test]
fn next_gen_takes_an_exposed_miner_in_range_without_chasing_it() {
    let f = Field::new();
    let factory = f.enemy(11, "FACTORY", (32, 10), 1000);
    let state = f.advance(vec![factory.clone(), f.enemy(12, "MINER", (15, 10), 1)]);
    assert_eq!(shots(&state, 12), 1);
    let state = f.advance(vec![factory.clone(), f.enemy(12, "MINER", (15, 10), 700)]);
    assert_eq!(shots(&state, 12), 2);
    assert_eq!(
        state
            .orders
            .values()
            .filter(|o| o.kind == ATTACK_MOVE)
            .count(),
        4
    );
    let state = f.advance(vec![factory, f.enemy(12, "MINER", (16, 10), 1)]);
    assert_eq!(shots(&state, 12), 0);
    assert!(state.orders.values().all(|order| order.kind == ATTACK_MOVE));
}

#[test]
fn next_gen_infantry_can_screen_without_overwriting_other_assignments() {
    let f = Field::new();
    let rifle = Own {
        kind: Kind::Infantry,
        type_id: f.key("RIFLE"),
        ..engineer_at(1, (10, 10))
    };
    let mut orders = Orders::new(f.key("Americans"), 1000, 1000);
    let mut state = ArmyState::default();
    orders.hold(2);
    let contacts = [f.enemy(11, "TOWER", (13, 10), 500)];
    objective::engage(
        &f.sim,
        &f.rules,
        &huts_view(1000, vec![], vec![]),
        &f.profiles,
        &mut state,
        &mut orders,
        &[
            &rifle,
            &f.tank(2),
            &Own {
                docked: true,
                ..f.tank(3)
            },
        ],
        contacts.iter(),
    );
    assert_eq!(state.orders[&1].target, 11);
    assert_eq!(state.orders.len(), 1);
}

#[test]
fn next_gen_picks_the_factory_over_a_cheap_neighbor_across_leans() {
    let f = Field::new();
    let memory = f.memory(&[
        f.enemy(11, "SHED", (10, 14), 200),
        f.enemy(12, "FACTORY", (14, 10), 1000),
    ]);
    for lean in 0..16 {
        assert_eq!(f.pick(&memory, &[11, 12], lean).id, 12);
    }
}

#[test]
fn next_gen_estimates_loss_of_power_per_opponent_and_per_plant() {
    let mut f = Field::new();
    let mut sites = [
        f.enemy(11, "PLANT", (14, 10), 600),
        f.enemy(12, "TOWER", (15, 10), 500),
        f.enemy(13, "SHED", (14, 11), 200),
        f.enemy(14, "PLANT", (48, 40), 600),
    ];
    // The second network is outside the list of reachable objectives.
    sites[3].owner = f.sim.intern("Germans");
    assert_ne!(sites[0].owner, sites[3].owner);
    assert_eq!(sites[1].kind, Kind::Defense);
    assert!(f.profiles.get(sites[1].type_id).unwrap().powered);
    let memory = f.memory(&sites);
    assert!(f.pick(&memory, &[11], 0).unpowers > 0);
    assert_eq!(f.pick(&memory, &[13], 0).unpowers, 0);
    // Taking out a second plant when the network is already short has
    // no additional effect on these two towers.
    let mut short = sites.to_vec();
    short.push(f.enemy(15, "TOWER", (15, 11), 500));
    assert_eq!(f.pick(&f.memory(&short), &[11], 0).unpowers, 0);
    sites[3].owner = sites[0].owner;
    let mut memory = f.memory(&sites);
    assert_eq!(f.pick(&memory, &[11], 0).unpowers, 0);
    memory.objects.get_mut(&14).unwrap().lost = true;
    assert!(f.pick(&memory, &[11], 0).unpowers > 0);
}

#[test]
fn mixed_home_guard_and_short_local_relief() {
    let f = Field::new();
    let mut own: Vec<_> = (1..=10).map(|i| f.tank(i)).collect();
    own[0].mission = Some(MissionType::Attack);
    own[1].mission = Some(MissionType::Guard);
    own[2].mission = Some(MissionType::Guard);
    own[2].cell = (35, 35);
    own[3].mission = Some(MissionType::Guard);
    own[9].kind = Kind::Infantry;
    own[9].type_id = f.key("RIFLE");
    own[9].hp = 100;
    let mut view = huts_view(1000, own, vec![]);
    view.base_center = (10, 10);
    view.enemies.push(f.key("Russians"));
    view.add_grouped_contact(f.enemy(60, "TANK", (15, 10), 300));
    let group: Vec<_> = view.army().collect();
    let guard = guard_worth(&view, &f.profiles, &group, 900, 2000, true, true);
    assert!(guard.contains(&10) && guard.contains(&1));
    let mut state = ArmyState::default();
    use crate::sim::commander_state::{Drop, Hunt, Leg, Trip};
    state.guard.push(5);
    state.hunt = Some(Hunt { units: vec![6], target: 60, cell: (15, 10), frame: 980 });
    state.trips.push(Trip {
        transport: 100, passengers: vec![7], leg: Leg::Boarding, frame: 980,
    });
    state.drops.push(Drop {
        lift: 101, passengers: vec![8], target: 60, landing: (15, 10),
        turns: vec![], leg: Leg::Boarding, frame: 980,
    });
    state.boarding.insert(10, (9, 980));
    let mut orders = Orders::new(view.owner, 1, 1000);
    let mut defenders = vec![];
    reinforce(
        &view,
        &f.sim,
        &f.profiles,
        &mut state,
        &mut orders,
        &group,
        &[4],
        &mut defenders,
    );
    assert!(!orders.held(4));
    assert_eq!(state.orders[&2].target, 60);
    assert!((5..=10).all(|id| !orders.held(id)));
    assert!(!orders.held(3));

    // A previously damaged idle tank does not summon reinforcements.
    view.own[0].mission = Some(MissionType::Guard);
    view.own[0].hp = 100;
    let group: Vec<_> = view.army().collect();
    let mut quiet = Orders::new(view.owner, 2, 1030);
    reinforce(
        &view,
        &f.sim,
        &f.profiles,
        &mut ArmyState::default(),
        &mut quiet,
        &group,
        &[],
        &mut Vec::new(),
    );
    assert!(quiet.into_groups().is_empty());
}

#[test]
fn two_fronts_stage_separately_before_either_attacks() {
    let mut f = Field::new();
    f.tuning.min_attack_value = 4000;
    f.tuning.guard = false;
    let mut v = huts_view(1800, (1..=24).map(|id| f.tank(id)).collect(), vec![]);
    v.base_center = (10, 30);
    v.seen = vec![
        f.enemy(100, "FACTORY", (50, 20), 1000),
        f.enemy(101, "REF", (50, 45), 1000),
    ];
    let memory = f.memory(&v.seen);
    let mut state = ArmyState::default();
    let run = |v: &View, s: &mut ArmyState| {
        let mut orders = Orders::new(v.owner, u64::from(v.frame), v.frame);
        fronts::direct(
            &f.sim,
            v,
            &memory,
            &f.profiles,
            &f.tuning,
            s,
            &mut orders,
            &mut v.army().collect(),
            false,
        );
    };
    run(&v, &mut state);
    assert_eq!(state.fronts.len(), 2);
    let plans = state.fronts.clone();
    assert!(v.army().all(|u| out_with_attack(&state, u.id)));
    for p in &plans {
        assert!(p.units.iter().all(|id| {
            state
                .orders
                .get(id)
                .is_some_and(|o| o.kind == MOVE && decode_cell_key(o.target) == p.stage)
        }));
    }
    assert!(plans[0].units.iter().all(|id| !plans[1].units.contains(id)));
    let mut recalled = state.clone();
    recalled.rally = (10, 30);
    let mut alarm = huts_view(v.frame + 30, v.own.clone(), Vec::new());
    alarm.base_center = v.base_center;
    alarm.seen = v.seen.clone();
    for u in &mut alarm.own {
        u.cell = (11, 30);
        u.mission = Some(MissionType::Move);
    }
    let mut defense = Orders::new(v.owner, 1830, 1830);
    // Unit 1 is already defending. Unit 2 has a higher priority order.
    let mut defenders: Vec<_> = alarm.army().filter(|u| u.id != 1).collect();
    defense.hold(2);
    fronts::direct(
        &f.sim,
        &alarm,
        &memory,
        &f.profiles,
        &f.tuning,
        &mut recalled,
        &mut defense,
        &mut defenders,
        true,
    );
    assert!(recalled.fronts.is_empty());
    assert!(defenders.is_empty());
    assert!(alarm.army().all(|u| !out_with_attack(&recalled, u.id)));
    assert_eq!(recalled.front_retry, alarm.frame + 900);
    let returning: Vec<_> = defense
        .groups()
        .iter()
        .flatten()
        .map(|env| match env.payload {
            Command::Move {
                entity_id,
                target_rx: 10,
                target_ry: 30,
            } => entity_id,
            _ => panic!("expected a move back to the rally point"),
        })
        .collect();
    assert_eq!(returning, (3..=24).collect::<Vec<_>>());
    assert!(returning.iter().all(|&id| defense.held(id)));

    let mut interrupted = state.clone();
    let partial = f.memory(&v.seen[..1]);
    let mut commands = Orders::new(v.owner, 2000, 2000);
    let mut members: Vec<_> = v.army().collect();
    fronts::direct(
        &f.sim,
        &v,
        &partial,
        &f.profiles,
        &f.tuning,
        &mut interrupted,
        &mut commands,
        &mut members,
        false,
    );
    assert!(interrupted.fronts.is_empty() && members.is_empty());
    assert_eq!(interrupted.front_retry, v.frame + 900);
    assert_ne!(plans[0].target, plans[1].target);
    assert_ne!(plans[0].stage, plans[1].stage);
    for (i, p) in plans.iter().enumerate() {
        for u in &mut v.own {
            if p.units.contains(&u.id) {
                u.cell = p.stage;
            }
        }
        v.frame += 30;
        run(&v, &mut state);
        assert_eq!(state.fronts.len(), 2);
        assert!(state.fronts.iter().all(|a| a.launch.is_some() == (i == 1)));
    }
    assert!(state.orders.values().all(|o| o.kind == ATTACK_MOVE));
}

#[test]
fn two_fronts_respect_recovery_and_keep_the_full_home_guard() {
    let mut f = Field::new();
    f.tuning.min_attack_value = 4000;
    f.tuning.guard = true;
    f.tuning.home_guard_percent = 25;
    let mut v = huts_view(1800, (1..=24).map(|id| f.tank(id)).collect(), vec![]);
    v.base_center = (10, 30);
    v.seen = vec![
        f.enemy(100, "FACTORY", (50, 20), 1000),
        f.enemy(101, "REF", (50, 45), 1000),
    ];
    let memory = f.memory(&v.seen);
    let mut state = ArmyState {
        retreat_frame: v.frame - RETREAT_COOLDOWN + 1,
        ..Default::default()
    };
    let mut remaining: Vec<_> = v.army().collect();
    let run = |s: &mut ArmyState, pool: &mut Vec<&Own>| {
        let mut orders = Orders::new(v.owner, 1, v.frame);
        fronts::direct(
            &f.sim,
            &v,
            &memory,
            &f.profiles,
            &f.tuning,
            s,
            &mut orders,
            pool,
            false,
        );
    };
    run(&mut state, &mut remaining);
    assert!(state.fronts.is_empty());
    assert_eq!(remaining.len(), 24);

    state.retreat_frame -= 1;
    run(&mut state, &mut remaining);
    assert_eq!(state.fronts.len(), 2);
    assert_eq!(remaining.len(), 6);
    assert!(remaining.iter().all(|u| !out_with_attack(&state, u.id)));
    assert_eq!(v.army().filter(|u| out_with_attack(&state, u.id)).count(), 18);
    let reserved = keep_guard(&v, &f.profiles, &f.tuning, &state, &remaining);
    assert!(remaining.iter().all(|u| reserved.contains(&u.id)));
}

#[test]
fn two_fronts_count_grouped_defenders_before_assembly_and_launch() {
    let mut f = Field::new();
    f.tuning.min_attack_value = 4000;
    f.tuning.attack_percent = 130;
    f.tuning.guard = false;
    let mut v = huts_view(1800, (1..=24).map(|id| f.tank(id)).collect(), vec![]);
    v.base_center = (10, 30);
    v.seen = vec![
        f.enemy(100, "FACTORY", (50, 20), 1000),
        f.enemy(101, "REF", (50, 45), 1000),
        f.enemy(102, "TANK", (49, 45), 300),
    ];
    v.enemies = vec![f.key("Russians")];
    let memory = f.memory(&v.seen);
    let run = |v: &View, state: &mut ArmyState| {
        let mut orders = Orders::new(v.owner, u64::from(v.frame), v.frame);
        fronts::direct(
            &f.sim,
            v,
            &memory,
            &f.profiles,
            &f.tuning,
            state,
            &mut orders,
            &mut v.army().collect(),
            false,
        );
    };
    let mut staging = ArmyState::default();
    run(&v, &mut staging);
    assert_eq!(staging.fronts.len(), 2);
    for i in 0..30 {
        let cell = (48 + i % 6, 39 + i / 6);
        v.add_grouped_contact(f.enemy(200 + u64::from(i), "TANK", cell, 300));
    }
    let mut fresh = ArmyState::default();
    run(&v, &mut fresh);
    assert!(
        fresh.fronts.is_empty(),
        "a formation must count at its actual strength"
    );
    v.frame += 30;
    run(&v, &mut staging);
    assert!(
        staging.fronts.is_empty(),
        "a reinforced target cancels assembly"
    );
}

#[test]
fn team_approach_requires_a_route_and_keeps_the_staged_time_when_attacking() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;

    let mut field = Field::new();
    let owner = field.key("Americans");
    let house = field.sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_is_human_for_test(false);
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &field.rules, 0, 0);

    let target = (50, 20);
    // Four slower infantry can change the pace of a thirteen-unit march.
    let infantry = (1..=4).map(|id| Own {
        type_id: field.key("RIFLE"),
        kind: Kind::Infantry,
        hp: 100,
        ..engineer_at(id, (10, 10))
    });
    let force = infantry.chain((5..=13).map(|id| field.tank(id))).collect();
    let mut view = huts_view(1800, force, vec![]);
    view.owner = owner;
    view.map_size = (64, 64);
    view.enemies = vec![field.key("Russians")];
    view.seen = vec![field.enemy(100, "FACTORY", target, 1000)];
    let memory = field.memory(&view.seen);
    let report = |field: &Field, posture, routes, sector, guard| {
        let tuning = BrainTuning {
            team_command: true,
            guard,
            home_guard_percent: 33,
            routes,
            ..field.tuning.clone()
        };
        let brief = TeamBrief {
            posture,
            role: TeamRole::Spearhead,
            since: view.frame,
            sector: Some(sector),
            defend_ally: None,
            defend_cell: (0, 0),
            defend_need: 0,
            combined_value: 14400,
            attackers: 2,
            launch_delay: 60,
            partner_advancing: false,
            relaxed: false,
        };
        think_keeping(
            &field.sim,
            &field.rules,
            &view,
            &memory,
            &field.profiles,
            &tuning,
            &mut ArmyState::default(),
            &mut Orders::new(owner, u64::from(view.frame), view.frame),
            &[],
            &mut Dice::new(1),
            &mut reach::Memo::default(),
            &mut Dangers::default(),
            Some(brief),
            &mut Vec::new(),
        )
        .1
        .unwrap()
    };

    assert_eq!(
        report(&field, TeamPosture::Stage, false, target, true).approach_time,
        None
    );
    let staged = report(&field, TeamPosture::Stage, true, target, true);
    assert!(
        staged
            .approach_time
            .is_some_and(|(goal, frames)| goal == target && frames > 0)
    );
    // The infantry stay behind when guarding. The remaining tanks
    // reach the same sector sooner than the full column would.
    let all = report(&field, TeamPosture::Stage, true, target, false);
    // Guard selection can move the rally point. Price each actual route
    // independently on this undefended field.
    let grid = Dangers::new(&view, &memory, &field.profiles, &[]);
    for (column, speed) in [(all, 5), (staged, 7)] {
        let tank = Own {
            cell: column.rally,
            ..field.tank(5)
        };
        let path = army_way(
            &field.sim,
            &field.profiles,
            &grid,
            &[&tank],
            column.rally,
            target,
        )
        .unwrap();
        let frames = approach_frames(column.rally, target, &path.turns, speed);
        assert_eq!(column.approach_time, Some((target, frames)));
    }
    field.sim.vera_commander_mut(owner).unwrap().team.report = Some(staged);
    assert_eq!(
        report(&field, TeamPosture::Assault, false, target, true).approach_time,
        staged.approach_time
    );
    assert_eq!(
        report(&field, TeamPosture::Assault, false, (20, 50), true).approach_time,
        None
    );
}

// Use real map positions and weapon selection for the firing check. The
// commander sees the occupied post in its survey.
fn occupied_post(f: &mut Field, x: u16) -> (Own, Seen) {
    let id = f
        .sim
        .spawn_object("ARTYTRUCK", "Americans", 10, 10, 0, &f.rules)
        .unwrap();
    let target = f
        .sim
        .spawn_object("POST", "Russians", x, 10, 0, &f.rules)
        .unwrap();
    let gun = Own {
        type_id: f.key("ARTYTRUCK"),
        ..f.tank(id)
    };
    let mut post = f.enemy(target, "POST", (x, 10), 500);
    post.cargo.push(f.key("RIFLE"));
    (gun, post)
}

#[test]
fn a_spy_raider_counts_the_occupant_even_when_the_building_has_no_weapon() {
    let mut f = Field::new();
    let (gun, mut post) = occupied_post(&mut f, 21);
    let mut view = huts_view(1000, vec![gun], vec![]);
    let us = f.profiles.get(f.key("RIFLE")).unwrap();
    let sees_fire = |v: &View| specialists::threats(&f.sim, &f.rules, v, &f.profiles, us)
        .into_iter().any(|(_, _, fixed, _, damage)| fixed && damage > 0);
    let cargo = std::mem::take(&mut post.cargo);
    view.seen.push(post);
    assert!(!sees_fire(&view));
    view.seen.last_mut().unwrap().cargo = cargo;
    assert!(sees_fire(&view));
}

#[test]
fn an_occupied_post_keeps_the_column_behind_its_battery() {
    let mut f = Field::new();
    let trailing = f
        .sim
        .spawn_object("ARTYTRUCK", "Americans", 5, 10, 0, &f.rules)
        .unwrap();
    let (truck, post) = occupied_post(&mut f, 21);
    let (gun, target) = (truck.id, post.id);
    let mut view = huts_view(
        1000,
        vec![
            Own {
                type_id: f.key("ARTYTRUCK"),
                cell: (5, 10),
                ..f.tank(trailing)
            },
            truck,
            f.tank(100),
            f.tank(101),
            f.tank(102),
        ],
        vec![],
    );
    view.seen.push(post);
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, 1000);
    let group: Vec<_> = view.army().collect();
    let firing = tactics::focus_siege_standoff(
        &f.sim,
        &f.rules,
        &view,
        &f.profiles,
        &f.tuning,
        &mut state,
        &mut orders,
        &group,
    );
    assert_eq!(
        firing,
        BTreeMap::from([(gun, tactics::Siege::ClearingGarrison)])
    );
    escorts::advance(
        &f.sim,
        &view,
        &f.profiles,
        &mut state,
        &mut orders,
        &group,
        &firing,
        (21, 10),
    );
    orders.attack_move(&mut state, &group, (21, 10));
    assert_eq!(state.orders[&gun].target, target);
    assert!((100..=102).all(|id| orders.held(id) && !state.orders.contains_key(&id)));
}

#[test]
fn a_lone_escort_stays_close_before_the_first_shot() {
    let f = Field::new();
    let truck = Own {
        type_id: f.key("ARTYTRUCK"),
        ..f.tank(1)
    };
    let view = huts_view(1000, vec![truck, f.tank(2)], vec![]);
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, 1000);
    let group: Vec<_> = view.army().collect();
    escorts::advance(
        &f.sim,
        &view,
        &f.profiles,
        &mut state,
        &mut orders,
        &group,
        &BTreeMap::new(),
        (25, 10),
    );
    orders.attack_move(&mut state, &group, (25, 10));
    assert_eq!(state.orders[&1].kind, ATTACK_MOVE);
    assert!(orders.held(2));
}

#[test]
fn a_garrison_keeps_only_the_local_escorts_in_place() {
    let mut f = Field::new();
    let (truck, post) = occupied_post(&mut f, 21);
    let gun = truck.id;
    let other = f
        .sim
        .spawn_object("ARTYTRUCK", "Americans", 10, 30, 0, &f.rules)
        .unwrap();
    let units = vec![
        truck,
        Own {
            type_id: f.key("ARTYTRUCK"),
            cell: (10, 30),
            ..f.tank(other)
        },
        f.tank(100),
        Own {
            cell: (5, 30),
            ..f.tank(101)
        },
    ];
    let mut view = huts_view(1000, units, vec![]);
    view.seen.push(post);
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, view.frame);
    let group: Vec<_> = view.army().collect();
    let firing = tactics::focus_siege_standoff(
        &f.sim,
        &f.rules,
        &view,
        &f.profiles,
        &f.tuning,
        &mut state,
        &mut orders,
        &group,
    );
    assert_eq!(
        firing,
        BTreeMap::from([(gun, tactics::Siege::ClearingGarrison)])
    );
    escorts::advance(
        &f.sim,
        &view,
        &f.profiles,
        &mut state,
        &mut orders,
        &group,
        &firing,
        (30, 30),
    );
    orders.attack_move(&mut state, &group, (30, 30));
    assert!(orders.held(100) && !state.orders.contains_key(&100));
    assert_eq!(state.orders[&other].kind, ATTACK_MOVE);
    assert_eq!(state.orders[&101].kind, MOVE);
    assert_eq!(decode_cell_key(state.orders[&101].target), (12, 30));
}

#[test]
fn a_moving_battery_stops_a_stale_attack_move_and_skips_a_prior_assignment() {
    let f = Field::new();
    let mut view = huts_view(
        1000,
        vec![
            Own {
                type_id: f.key("ARTYTRUCK"),
                ..f.tank(1)
            },
            f.tank(2),
            f.tank(3),
        ],
        vec![],
    );
    let mut state = ArmyState::default();
    let mut earlier = Orders::new(view.owner, 1, 970);
    earlier.attack_move(&mut state, &[&view.own[1]], (45, 10));
    view.own[1].mission = Some(MissionType::Guard);
    let mut orders = Orders::new(view.owner, 2, view.frame);
    orders.hold(3);
    let group: Vec<_> = view.army().collect();
    escorts::advance(
        &f.sim,
        &view,
        &f.profiles,
        &mut state,
        &mut orders,
        &group,
        &BTreeMap::new(),
        (25, 10),
    );
    assert!(orders.held(2) && !state.orders.contains_key(&2));
    let commands: Vec<_> = orders
        .groups()
        .iter()
        .flatten()
        .map(|e| &e.payload)
        .collect();
    assert!(matches!(
        commands.as_slice(),
        [Command::Stop { entity_id: 2 }]
    ));
}

#[test]
fn a_ship_escorts_the_launcher_only_on_connected_water() {
    use crate::sim::arena_fixture::flood;
    let mut f = Field::new();
    flood(
        &mut f.sim,
        &f.rules,
        64,
        (0..50).flat_map(|y| (0..64).filter(|&x| x != 32 && x != 33).map(move |x| (x, y))),
    );
    let ship = |id, name: &str, cell| Own {
        type_id: f.key(name),
        kind: Kind::Naval,
        cell,
        ..f.tank(id)
    };
    let view = huts_view(
        1000,
        vec![
            ship(1, "LAUNCHER", (30, 22)),
            ship(2, "SCREEN", (29, 16)),
            ship(3, "SCREEN", (34, 22)),
        ],
        vec![],
    );
    assert!(counterbattery::same_sea(&f.sim, (30, 22), (29, 16)));
    assert!(!counterbattery::same_sea(&f.sim, (30, 22), (34, 22)));
    let fleet: Vec<_> = view.army().collect();
    let target = (55, (30, 53), f.key("FACTORY"));
    for enabled in [false, true] {
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 1, view.frame);
        let tuning = BrainTuning {
            next_gen: true,
            multi_tactics: enabled,
            min_attack_value: 0,
            ..Default::default()
        };
        lead_navy(
            &f.sim,
            &f.rules,
            &view,
            &Memory::default(),
            &f.profiles,
            &tuning,
            &mut state,
            &mut orders,
            &fleet,
            &[target],
            &mut vec![],
        );
        assert_eq!(state.naval_target, Some(target.0));
        assert_eq!(state.orders[&1].kind, ATTACK_MOVE);
        assert!(!orders.held(3));
        assert_eq!(orders.held(2), enabled);
        if enabled {
            assert_eq!(state.orders[&2].kind, MOVE);
            assert_eq!(decode_cell_key(state.orders[&2].target), (27, 24));
        } else {
            assert_eq!(state.orders[&2].kind, ATTACK_MOVE);
        }
    }
}

#[test]
fn a_ship_escorts_off_the_bow_without_stopping_the_launcher() {
    use crate::sim::arena_fixture::flood;
    let mut f = Field::new();
    flood(
        &mut f.sim,
        &f.rules,
        64,
        (1..62).flat_map(|y| (1..62).map(move |x| (x, y))),
    );
    for side in [-1i16, 1] {
        let mut state = ArmyState::default();
        let mut run = |gun, escort, frame| {
            let ship = |id, name: &str, cell| Own {
                type_id: f.key(name),
                kind: Kind::Naval,
                cell,
                ..f.tank(id)
            };
            let view = huts_view(
                frame,
                vec![ship(1, "LAUNCHER", gun), ship(2, "SCREEN", escort)],
                vec![],
            );
            let mut orders = Orders::new(view.owner, 1, view.frame);
            let group: Vec<_> = view.army().collect();
            escorts::advance(
                &f.sim,
                &view,
                &f.profiles,
                &mut state,
                &mut orders,
                &group,
                &BTreeMap::new(),
                (37, 24),
            );
            assert!(orders.held(2) && !orders.held(1));
            let order = state.orders[&2];
            assert_eq!(order.kind, MOVE);
            (decode_cell_key(order.target), orders.groups().len())
        };
        let y = 24u16.checked_add_signed(side * 2).unwrap();
        let (slot, count) = run((24, 24), (20, y), 1000);
        assert_eq!(count, 1);
        assert_eq!(slot, (26, 24u16.checked_add_signed(side * 3).unwrap()));
        assert_eq!(run((25, 24), (24, y), 1015), (slot, 0));
        assert_eq!(run((27, 24), slot, 1030), (slot, 0));
        let (next, count) = run((29, 24), slot, 1045);
        assert_eq!(count, 1);
        assert_eq!(next.1, slot.1);
        assert!(next.0 > slot.0);
    }
}

#[test]
fn another_ship_passing_closer_does_not_swap_the_escort() {
    let mut f = Field::new();
    crate::sim::arena_fixture::flood(
        &mut f.sim,
        &f.rules,
        64,
        (1..62).flat_map(|y| (1..62).map(move |x| (x, y))),
    );
    let mut state = ArmyState::default();
    let mut run = |gun, following, other, frame| {
        let ship = |id, name: &str, cell| Own {
            type_id: f.key(name),
            kind: Kind::Naval,
            cell,
            ..f.tank(id)
        };
        let view = huts_view(
            frame,
            vec![
                ship(1, "LAUNCHER", gun),
                ship(2, "SCREEN", following),
                ship(3, "SCREEN", other),
            ],
            vec![],
        );
        let mut orders = Orders::new(view.owner, 1, view.frame);
        let group: Vec<_> = view.army().collect();
        escorts::advance(
            &f.sim,
            &view,
            &f.profiles,
            &mut state,
            &mut orders,
            &group,
            &BTreeMap::new(),
            (37, 24),
        );
        (orders.held(2), orders.held(3), orders.groups().len())
    };
    assert_eq!(run((24, 24), (20, 22), (30, 27), 1000), (true, false, 1));
    assert_eq!(run((25, 24), (23, 21), (26, 24), 1015), (true, false, 0));
    // A ship that fell out of reach gives way.
    assert_eq!(run((34, 24), (23, 21), (30, 24), 1030), (false, true, 1));
}

#[test]
fn a_destroyer_follows_astern_in_a_one_cell_channel() {
    let mut f = Field::new();
    crate::sim::arena_fixture::flood(&mut f.sim, &f.rules, 64, (1..62).map(|x| (x, 24)));
    let run = |state: &mut ArmyState, x, y, frame| {
        let ship = |id, name: &str, x| Own {
            type_id: f.key(name),
            kind: Kind::Naval,
            cell: (x, 24),
            ..f.tank(id)
        };
        let view = huts_view(
            frame,
            vec![ship(1, "LAUNCHER", x), ship(2, "SCREEN", y)],
            vec![],
        );
        let mut orders = Orders::new(view.owner, 1, view.frame);
        let group: Vec<_> = view.army().collect();
        escorts::advance(
            &f.sim,
            &view,
            &f.profiles,
            state,
            &mut orders,
            &group,
            &BTreeMap::new(),
            (36, 24),
        );
        let held = orders.held(2);
        let issued = orders.groups().len();
        orders.attack_move(state, &group, (36, 24));
        (held, issued)
    };
    let mut state = ArmyState::default();
    assert_eq!(run(&mut state, 24, 18, 1000), (true, 1));
    assert_eq!(decode_cell_key(state.orders[&2].target), (22, 24));
    assert_eq!(run(&mut state, 25, 22, 1015), (true, 0));
    assert_eq!(run(&mut state, 26, 22, 1030), (true, 0));
    assert_eq!(state.orders[&2].kind, MOVE);
    let mut ahead = ArmyState::default();
    assert_eq!(run(&mut ahead, 24, 26, 1000), (false, 0));
    assert_eq!(ahead.orders[&2].kind, ATTACK_MOVE);
    assert_eq!(decode_cell_key(ahead.orders[&2].target), (36, 24));
    assert_eq!(run(&mut ahead, 34, 35, 1135), (false, 0));
    assert_eq!(ahead.orders[&2].kind, ATTACK_MOVE);
    assert_eq!(run(&mut ahead, 35, 36, 1150), (false, 0));
    assert_eq!(run(&mut ahead, 36, 37, 1165), (true, 1));
    assert!(!ahead.orders.contains_key(&2));
}

#[test]
fn an_escort_ahead_leaves_room_for_one_behind() {
    let mut f = Field::new();
    crate::sim::arena_fixture::flood(&mut f.sim, &f.rules, 64, (1..62).map(|x| (x, 24)));
    let ship = |id, name: &str, x| Own {
        type_id: f.key(name),
        kind: Kind::Naval,
        cell: (x, 24),
        ..f.tank(id)
    };
    let view = huts_view(
        1000,
        vec![
            ship(1, "LAUNCHER", 24),
            ship(2, "SCREEN", 26),
            ship(3, "SCREEN", 18),
        ],
        vec![],
    );
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, view.frame);
    let group: Vec<_> = view.army().collect();
    escorts::advance(
        &f.sim,
        &view,
        &f.profiles,
        &mut state,
        &mut orders,
        &group,
        &BTreeMap::new(),
        (36, 24),
    );
    assert!(!orders.held(2));
    assert!(orders.held(3));
    orders.attack_move(&mut state, &group, (36, 24));
    assert_eq!(state.orders[&2].kind, ATTACK_MOVE);
    assert_eq!(state.orders[&3].kind, MOVE);
    assert_eq!(decode_cell_key(state.orders[&3].target), (22, 24));
}

#[test]
fn a_diagonal_escort_keeps_its_position_while_the_ship_waits() {
    let mut f = Field::new();
    crate::sim::arena_fixture::flood(
        &mut f.sim,
        &f.rules,
        64,
        (1..62).flat_map(|y| (1..62).map(move |x| (x, y))),
    );
    let mut state = ArmyState::default();
    let mut run = |cell, gun, goal, frame| {
        let ship = |id, name: &str, cell| Own {
            type_id: f.key(name),
            kind: Kind::Naval,
            cell,
            ..f.tank(id)
        };
        let view = huts_view(
            frame,
            vec![ship(1, "LAUNCHER", gun), ship(2, "SCREEN", cell)],
            vec![],
        );
        let mut orders = Orders::new(view.owner, 1, view.frame);
        let group: Vec<_> = view.army().collect();
        escorts::advance(
            &f.sim,
            &view,
            &f.profiles,
            &mut state,
            &mut orders,
            &group,
            &BTreeMap::new(),
            goal,
        );
        assert!(orders.held(2));
        assert_eq!(state.orders[&2].kind, MOVE);
        (
            orders.groups().len(),
            decode_cell_key(state.orders[&2].target),
        )
    };
    let (count, slot) = run((20, 25), (24, 24), (36, 36), 1000);
    assert_eq!(count, 1);
    assert_eq!(distance_sq(slot, (24, 24)), 26);
    assert_eq!(run(slot, (24, 24), (36, 36), 1015), (0, slot));
    // The bombardment ship can stop to fire short of its final approach.
    // Keep the screen close when an old position is now too far astern.
    let (count, next) = run(slot, (26, 24), (27, 24), 1030);
    assert_eq!(count, 1);
    assert!(distance_sq(next, (26, 24)) <= 25);
}

#[test]
fn a_tank_across_a_channel_keeps_its_own_orders() {
    let mut f = Field::new();
    crate::sim::arena_fixture::flood(
        &mut f.sim,
        &f.rules,
        64,
        (0..64).flat_map(|y| [(31, y), (32, y)]),
    );
    let view = huts_view(
        1000,
        vec![
            Own {
                type_id: f.key("ARTYTRUCK"),
                cell: (30, 25),
                ..f.tank(1)
            },
            Own {
                cell: (33, 25),
                ..f.tank(2)
            },
            Own {
                cell: (24, 25),
                ..f.tank(3)
            },
        ],
        vec![],
    );
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, view.frame);
    let group: Vec<_> = view.army().collect();
    escorts::advance(
        &f.sim,
        &view,
        &f.profiles,
        &mut state,
        &mut orders,
        &group,
        &BTreeMap::new(),
        (30, 45),
    );
    assert!(!orders.held(2));
    assert!(orders.held(3));
    assert_eq!(decode_cell_key(state.orders[&3].target), (30, 27));
}

#[test]
fn a_gun_inside_minimum_range_leaves_the_garrison_to_the_tank() {
    for (x, task) in [
        (13, tactics::Siege::Unscreened),
        (18, tactics::Siege::ClearingGarrison),
    ] {
        let mut f = Field::new();
        let (truck, post) = occupied_post(&mut f, x);
        let gun = truck.id;
        let id = f
            .sim
            .spawn_object("TANK", "Americans", 11, 10, 0, &f.rules)
            .unwrap();
        let mut view = huts_view(
            1000,
            vec![
                truck,
                Own {
                    cell: (11, 10),
                    ..f.tank(id)
                },
            ],
            vec![],
        );
        view.seen.push(post);
        let group: Vec<_> = view.army().collect();
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 1, view.frame);
        let assignments = tactics::focus_siege_standoff(
            &f.sim,
            &f.rules,
            &view,
            &f.profiles,
            &f.tuning,
            &mut state,
            &mut orders,
            &group,
        );
        assert_eq!(assignments.get(&gun), Some(&task));
        escorts::advance(
            &f.sim,
            &view,
            &f.profiles,
            &mut state,
            &mut orders,
            &group,
            &assignments,
            (x, 10),
        );
        let post = &view.seen[0];
        if task == tactics::Siege::Unscreened {
            assert!(!orders.held(gun) && !orders.held(id));
            assert_eq!(orders.remaining_hp(post), 500);
            assert!(!state.orders.contains_key(&gun));
        } else {
            assert!(orders.held(gun) && orders.held(id));
            assert!(orders.remaining_hp(post) < 500);
        }
    }
}

#[test]
fn a_second_artillery_target_does_not_leave_a_close_garrison_unanswered() {
    for extra_target in [false, true] {
        let mut f = Field::new();
        let (truck, post) = occupied_post(&mut f, 13);
        let gun = truck.id;
        let garrison = post.id;
        let tank = f
            .sim
            .spawn_object("TANK", "Americans", 11, 10, 0, &f.rules)
            .unwrap();
        let (mut view, mut state) = f.wave(vec![post]);
        view.own = vec![
            truck,
            Own {
                cell: (11, 10),
                ..f.tank(tank)
            },
        ];
        state.wave = vec![gun, tank];
        let plant = extra_target.then(|| {
            let plant = f
                .sim
                .spawn_object("PLANT", "Russians", 18, 10, 0, &f.rules)
                .unwrap();
            view.seen.push(f.enemy(plant, "PLANT", (18, 10), 600));
            plant
        });
        let orders = f.decide(&view, &mut state);
        assert_eq!(state.orders[&tank].target, garrison);
        assert!(orders.groups().iter().flatten().any(|env| {
            env.payload
                == Command::Attack {
                    attacker_id: tank,
                    target_id: garrison,
                }
        }));
        if let Some(plant) = plant {
            assert_eq!(state.orders[&gun].target, plant);
        }
    }
}

#[test]
fn two_escorts_share_one_formation_move() {
    let f = Field::new();
    let view = huts_view(
        1000,
        vec![
            Own {
                type_id: f.key("ARTYTRUCK"),
                ..f.tank(1)
            },
            Own {
                cell: (6, 9),
                ..f.tank(2)
            },
            Own {
                cell: (6, 11),
                ..f.tank(3)
            },
            Own {
                cell: (4, 10),
                ..f.tank(4)
            },
        ],
        vec![],
    );
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, view.frame);
    let group: Vec<_> = view.army().collect();
    escorts::advance(
        &f.sim,
        &view,
        &f.profiles,
        &mut state,
        &mut orders,
        &group,
        &BTreeMap::new(),
        (30, 10),
    );
    assert!(orders.held(2) && orders.held(3) && !orders.held(4));
    assert_eq!(orders.groups().len(), 1);
    let units: Vec<_> = orders.groups()[0]
        .iter()
        .map(|env| match env.payload {
            Command::Move {
                entity_id,
                target_rx: 12,
                target_ry: 10,
            } => entity_id,
            _ => panic!("expected one formation move toward the launcher"),
        })
        .collect();
    assert_eq!(units, vec![2, 3]);
}

#[test]
fn a_long_march_does_not_use_up_the_wait_before_contact() {
    let f = Field::new();
    let units = (1..=12).map(|id| Own {
        cell: if id <= 6 { (20,12) } else { (20,28) }, ..f.tank(id)
    }).collect();
    let mut view = huts_view(1000, units, vec![]);
    view.seen.push(f.enemy(50,"TOWER",(35,20),500));
    let mut state = ArmyState { step: (27,20), step_frame: 400, ..Default::default() };
    let run = |v:&View, state:&mut ArmyState| {
        let mut orders = Orders::new(v.owner,1,v.frame);
        staging::regroup(&f.sim,v,&f.profiles,state,&mut orders,&v.army().collect::<Vec<_>>(),(20,20))
    };
    assert!(run(&view,&mut state));
    assert_eq!(state.assembly.unwrap().started, 1000);
    view.frame += 180;
    assert!(!run(&view,&mut state));
    assert!(state.assembly.unwrap().released);
}

#[test]
fn an_artillery_column_forms_before_its_own_first_salvo() {
    let f = Field::new();
    let units = (1..=12).map(|id| Own {
        cell: if id <= 6 { (20,12) } else { (20,28) },
        type_id: if id == 1 { f.key("ARTYTRUCK") } else { f.key("TANK") },
        ..f.tank(id)
    }).collect();
    let mut view = huts_view(1000, units, vec![]);
    view.seen.push(f.enemy(50,"FACTORY",(42,20),500));
    let mut state = ArmyState { step: (27,20), step_frame: 400, ..Default::default() };
    let mut orders = Orders::new(view.owner,1,view.frame);
    assert!(staging::regroup(&f.sim,&view,&f.profiles,&mut state,&mut orders,
        &view.army().collect::<Vec<_>>(),(20,20)));
}

#[test]
fn local_intercepts_use_live_crush_immunity_and_respect_existing_duties() {
    let mut f = Field::new();
    let id = f.sim.spawn_object("RIFLE", "Russians", 11, 10, 0, &f.rules).unwrap();
    let flyer = f.sim.spawn_object("JET", "Russians", 10, 12, 0, &f.rules).unwrap();
    let tank = f.sim.spawn_object("TANK", "Americans", 10, 10, 0, &f.rules).unwrap();
    let miner = f.sim.spawn_object("MINER", "Russians", 13, 10, 0, &f.rules).unwrap();
    let other = f.sim.spawn_object("MINER", "Russians", 21, 10, 0, &f.rules).unwrap();
    let mut v = huts_view(900, vec![f.tank(tank)], vec![]);
    v.enemies = vec![f.key("Russians")];
    v.seen = vec![f.enemy(id, "RIFLE", (11, 10), 100)];
    let decide = |f: &Field, v: &View, held: bool| {
        let mut s = ArmyState::default();
        let mut o = Orders::new(v.owner, 900, 900);
        if held { o.hold(tank); }
        intercept::local(&f.sim, &f.rules, v, &f.profiles, &mut s, &mut o, &[&v.own[0]]);
        s.orders.get(&tank).map(|x| (x.kind, x.target))
    };
    assert_eq!(decide(&f, &v, false), Some((CRUSH_MOVE, cell_key((11,10)))));
    assert_eq!(decide(&f, &v, true), None);
    let mut attack = ArmyState::default();
    attack.wave.push(tank);
    let mut orders = Orders::new(v.owner, 900, 900);
    v.seen[0].kind = Kind::Infantry;
    objective::engage(&f.sim, &f.rules, &v, &f.profiles, &mut attack, &mut orders,
        &[&v.own[0]], v.seen.iter());
    assert_eq!(attack.orders[&tank].kind, CRUSH_MOVE);
    assert!(attack.wave.contains(&tank));
    v.seen = vec![f.enemy(flyer, "JET", (10, 12), 150)];
    assert_eq!(decide(&f, &v, false), None, "a flying infantry profile is not a ground victim");
    v.seen = vec![f.enemy(id, "RIFLE", (11, 10), 100)];
    v.seen[0].invulnerable = true;
    assert_eq!(decide(&f, &v, false), None);
    v.seen[0].invulnerable = false;
    v.seen.push(f.enemy(1000, "TOWER", (14, 10), 500));
    assert_eq!(decide(&f, &v, false), None);
    v.seen = vec![f.enemy(miner, "MINER", (13, 10), 700)];
    assert_eq!(decide(&f, &v, false), Some((ATTACK, miner)));
    let mut chase = ArmyState::default();
    chase.orders.insert(tank, LastOrder { kind: ATTACK, target: miner, frame: v.frame });
    let close = |sim: &Simulation, v: &View| intercept::finishing_miner(
        sim, v, &f.profiles, &chase, &v.own[0], f.profiles.get(v.own[0].type_id).unwrap()
    );
    assert!(!close(&f.sim,&v));
    v.seen[0].hp = 50;
    assert!(!close(&f.sim,&v), "the last order alone cannot hold a tank");
    assert!(f.sim.apply_command("Americans", &Command::Attack {attacker_id: tank, target_id: miner}, Some(&f.rules)));
    assert!(close(&f.sim,&v));
    v.seen[0] = f.enemy(other, "MINER", (21, 10), 700);
    assert_eq!(decide(&f, &v, false), None);
    v.own.push(Own { type_id: f.key("REF"), kind: Kind::Building, ..engineer_at(2,(17, 10)) });
    assert_eq!(decide(&f, &v, false), Some((ATTACK_MOVE, cell_key((21,10)))));
}

#[test]
fn local_intercepts_count_every_patrol_and_do_not_chase_into_a_building() {
    for blocked in [false, true] {
        let mut f = Field::new();
        let mut tanks = Vec::new();
        for y in 9..=12 {
            let id = f.sim.spawn_object("TANK", "Americans", 10, y, 0, &f.rules).unwrap();
            tanks.push(Own { cell: (10, y), ..f.tank(id) });
        }
        // Model a sighting at a blocked cell without putting the miner
        // and building on top of one another in the live occupancy grid.
        let x = if blocked { 22 } else { 21 };
        let miner = f.sim.spawn_object("MINER", "Russians", x, 10, 0, &f.rules).unwrap();
        let mut v = huts_view(900, tanks, vec![]);
        v.owner = f.key("Americans");
        v.enemies = vec![f.key("Russians")];
        v.seen = vec![f.enemy(miner, "MINER", (21, 10), 700)];
        v.own.push(Own {
            type_id: f.key("REF"),
            kind: Kind::Building,
            ..engineer_at(100, (17, 10))
        });
        if blocked {
            // The reported cell now has a friendly building on it.
            f.sim.spawn_object("SHED", "Americans", 21, 10, 0, &f.rules).unwrap();
        }
        let avoid = StructureAvoidance::new(&f.sim, &f.rules, &v, &f.profiles);
        let mut orders = Orders::new(v.owner, 900, 900).with_structure_avoidance(avoid);
        assert_eq!(orders.blocks_ground_cell((21, 10), false), blocked);
        let spare: Vec<_> = v.own[..4].iter().collect();
        let mut state = ArmyState::default();
        let sent = intercept::local(
            &f.sim, &f.rules, &v, &f.profiles, &mut state, &mut orders, &spare,
        );
        let issued = orders.groups().iter().flatten().count();
        assert_eq!(issued, if blocked { 0 } else { 2 });
        assert_eq!(sent.len(), issued);
        assert!(sent.iter().all(|unit| orders.held(unit.id)));
    }
}

#[test]
fn miner_reserves_use_live_fire_and_do_not_chase_a_sortie() {
    use crate::sim::commander_state::UnitTask;
    for (threat, defender, opposite, cell) in [
        ("RAIDER", "SCOUT", "TANK", (34, 10)),
        ("TANK", "TANK", "SCOUT", (18, 10)),
        ("TANK", "TANK", "SCOUT", (47, 10)),
    ] {
        let mut f = Field::new();
        let miner = f
            .sim
            .spawn_object("MINER", "Americans", 21, 10, 0, &f.rules)
            .unwrap();
        let id = f
            .sim
            .spawn_object(threat, "Russians", cell.0, cell.1, 0, &f.rules)
            .unwrap();
        let mut own = vec![Own {
            kind: Kind::Harvester,
            cell: (21, 10),
            type_id: f.key("MINER"),
            ..f.tank(miner)
        }];
        for (i, kind) in [opposite, defender, defender, defender]
            .into_iter()
            .enumerate()
        {
            let pos = (15 - i as u16, 10);
            let u = f
                .sim
                .spawn_object(kind, "Americans", pos.0, pos.1, 0, &f.rules)
                .unwrap();
            own.push(Own {
                cell: pos,
                type_id: f.key(kind),
                mission: Some(MissionType::Move),
                ..f.tank(u)
            });
        }
        let approach = cell.0 == 47;
        if approach {
            own.push(Own { type_id:f.key("REF"), kind:Kind::Building, ..engineer_at(1000,(20,13)) });
        }
        let mut v = huts_view(900, own, vec![]);
        v.enemies = vec![f.key("Russians")];
        v.seen = vec![f.enemy(id, threat, cell, 180)];
        let mut s = ArmyState::default();
        s.tasks.insert(
            v.own[2].id,
            UnitTask {
                duty: Duty::Evade,
                since: 880,
                confirmed: 890,
                resume_wave: None,
            },
        );
        let mut o = Orders::new(v.owner, 900, 900);
        o.start_tasks(&mut s, &v, false);
        let spare = v.own.iter().skip(1).collect::<Vec<_>>();
        assert!(
            intercept::protect_miners(&f.sim, &f.rules, &v, &f.profiles, &mut s, &mut o, &spare)
                .is_empty()
        );
        assert!(f.sim.apply_command(
            "Russians",
            &Command::Attack {
                attacker_id: id,
                target_id: miner
            },
            Some(&f.rules)
        ));
        let sent =
            intercept::protect_miners(&f.sim, &f.rules, &v, &f.profiles, &mut s, &mut o, &spare);
        o.finish_tasks(&mut s, &mut vec![]);
        if approach {
            assert_eq!(sent.len(), 1);
            let order = &s.orders[&sent[0].id];
            assert_eq!((order.kind,order.target),(ATTACK_MOVE,cell_key((24,10))));
            continue;
        }
        assert_eq!(
            sent.iter().map(|u| u.id).collect::<Vec<_>>(),
            [v.own[3].id, v.own[4].id],
            "{threat} {:?}",
            s.orders
        );
        let order = &s.orders[&sent[0].id];
        if threat == "RAIDER" {
            assert_eq!(
                (order.kind, order.target),
                (ATTACK_MOVE, cell_key((21, 10)))
            );
        } else {
            assert_eq!((order.kind, order.target), (ATTACK, id));
        }
    }
}

#[test]
fn a_crush_holds_across_thinks_without_reselection_and_expires() {
    use crate::sim::commander_state::CommanderState;
    let mut s = CommanderState::default();
    let mut v = huts_view(90, vec![Field::new().tank(7)], vec![]);
    for (frame, keep) in [(90, true), (120, true), (150, true), (180, false)] {
        v.frame = frame;
        let mut o = Orders::new(v.owner, u64::from(frame), frame);
        o.start_tasks(&mut s.army, &v, false);
        if frame == 90 {
            o.crush_move(&mut s.army, &v.own[0], (14, 10));
        }
        o.finish_tasks(&mut s.army, &mut vec![]);
        assert_eq!(s.holds_vehicle(7), keep, "frame {frame}");
        v.own[0].mission = Some(MissionType::Move);
    }
}

#[test]
fn a_wave_can_walk_away_from_the_objective_to_reach_a_ramp_but_cannot_wait_forever() {
    let field = Field::new();
    let (mut view, mut state) = field.wave(vec![field.enemy(700, "PLANT", (48, 10), 600)]);
    let bend = (10, 42);
    state.route = vec![bend, (48, 42)];
    state.via = Some(bend);
    state.step = bend;
    state.progress_distance = i32::MAX;
    field.decide(&view, &mut state);
    assert_eq!(state.via, Some(bend));
    let initial = state.progress_distance;
    // The waypoint was assigned, but the tanks are still on their way.
    for tank in &mut view.own {
        tank.cell = (10, 22);
    }
    view.frame += STALL_FRAMES + 30;
    field.decide(&view, &mut state);
    assert_eq!(state.progress_frame, view.frame);
    assert!(state.progress_distance < initial);
    assert_eq!(state.via, Some(bend));

    // A stationary column gets no credit for the passing of a step deadline.
    view.frame += STALL_FRAMES;
    field.decide(&view, &mut state);
    view.frame += 30;
    field.issue_orders(&view, &mut state);
    assert_eq!(state.mode, Mode::Retreat);
    assert_eq!(state.retreat_frame, view.frame);
    assert!(state.wave.is_empty());
    assert!(
        state.avoid.iter().any(|&(id, until)| id == 700 && until > view.frame)
    );
}

#[test]
fn stragglers_do_not_keep_the_rest_of_a_wave_at_a_turn() {
    let field = Field::new();
    let (mut view, mut state) = field.wave(vec![field.enemy(700, "PLANT", (48, 10), 600)]);
    let bend = (10, 42);
    state.route = vec![bend, (48, 42)];
    state.via = Some(bend);
    state.step = bend;
    // Four of six tanks are there. The other two, far behind, pull the
    // column's middle out of reach of the turn.
    for (i, tank) in view.own.iter_mut().enumerate() {
        tank.cell = if i < 4 { bend } else { (10, 12) };
    }
    field.decide(&view, &mut state);
    assert_eq!(state.route, [(48, 42)]);
    assert_eq!(state.via, Some((48, 42)));
}

/// A field with a cliff down its middle: high ground to the left, and one
/// ramp, near the top.
fn cliff_field() -> Field {
    use crate::map::resolved_terrain::{test_clear_cell, test_grid};
    use crate::sim::pathfinding::PathGrid;
    use crate::sim::pathfinding::zone::ZoneGrid;

    let mut field = Field::new();
    let terrain = test_grid(83, 64, |x, y| {
        let mut cell = test_clear_cell(x, y);
        cell.level = if x < 40 {
            4
        } else if (8..=11).contains(&y) {
            3u16.saturating_sub(x - 40) as u8
        } else {
            0
        };
        cell
    });
    let paths = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&paths, &terrain, &[], 83, 64);
    *field.sim.path_grid_mut_for_test() = Some(paths.into());
    *field.sim.zone_grid_mut_for_test() = Some(zones.into());
    *field.sim.resolved_terrain_mut_for_test() = Some(terrain);
    field
}

fn climbs_the_ramp(turns: &[(u16, u16)]) -> bool {
    turns.iter().any(|&(_, y)| (8..=11).contains(&y))
}

#[test]
fn a_way_starts_where_most_of_the_units_stand_and_not_on_the_cliff_between_them() {
    let field = cliff_field();
    // Four tanks are under the cliff. Two on top pull the middle up there.
    let tanks: Vec<_> = (1..=6)
        .map(|id| Own {
            cell: if id <= 4 { (43, 50 + id as u16) } else { (20, 52) },
            ..field.tank(id)
        })
        .collect();
    let group: Vec<_> = tanks.iter().collect();
    let center = centroid(&group).unwrap();
    assert!(center.0 < 40);
    assert_eq!(way_start(&field.sim, &group, center), (43, 52));
    let view = huts_view(1000, tanks.clone(), Vec::new());
    let dangers = Dangers::new(&view, &Memory::default(), &field.profiles, &[]);
    let way = army_way(&field.sim, &field.profiles, &dangers, &group, center, (10, 52)).unwrap();
    assert!(climbs_the_ramp(&way.turns), "{way:?}");
}

#[test]
fn a_search_for_the_enemy_takes_the_ramp_and_keeps_its_way() {
    let field = cliff_field();
    let tank = field.enemy(701, "TANK", (20, 52), 300);
    let (mut view, mut state) = field.wave(vec![tank, field.enemy(700, "PLANT", (10, 30), 600)]);
    for own in &mut view.own {
        own.cell = (46, 52);
    }
    // The only building known was given up on.
    state.avoid = vec![(700, 90_000)];
    state.target = None;
    state.target_cell = (70, 20);
    let memory = field.memory(&view.seen);
    let dangers = Dangers::new(&view, &memory, &field.profiles, &[]);
    let plant = &view.seen[1];
    let sites = [(plant.id, plant.cell, plant.type_id)];
    let mut first = None;
    for frame in [1000, 1030] {
        view.frame = frame;
        let units: Vec<_> = view.own.iter().collect();
        let mut orders = Orders::new(view.owner, u64::from(frame), frame);
        advance(
            &field.sim,
            &field.rules,
            &view,
            &memory,
            &field.profiles,
            &field.tuning,
            &mut state,
            &mut orders,
            &units,
            &bands(&field.sim, &field.profiles, &units),
            &[],
            &sites,
            &[],
            Some(&dangers),
            &mut Vec::new(),
        );
        assert_eq!(state.mode, Mode::Advance);
        assert_eq!((state.target, state.target_cell), (None, (20, 52)));
        assert!(climbs_the_ramp(&state.route), "{:?}", state.route);
        assert_eq!(state.via, state.route.first().copied());
        // The march counts as long as it is, not as the cliff is near.
        assert!(state.progress_distance > 60, "{}", state.progress_distance);
        assert_eq!(*first.get_or_insert(state.route.clone()), state.route);
    }
}

#[test]
fn a_split_column_takes_its_turn_even_when_the_detour_leads_away_from_the_target() {
    let field = cliff_field();
    let (mut view, mut state) = field.wave(vec![field.enemy(700, "PLANT", (12, 10), 600)]);
    let turn = (58, 42);
    let next = (46, 10);
    state.route = vec![turn, next];
    state.via = Some(turn);
    state.step = turn;
    state.progress_distance = i32::MAX;
    // Neither half is anywhere near the middle. The group at the turn is
    // farther from the objective, but it has reached the path around the cliff.
    for (i, unit) in view.own.iter_mut().enumerate() {
        unit.cell = if i < 3 { turn } else { (6, 42) };
    }
    field.decide(&view, &mut state);
    assert_eq!(state.via, Some(next));
    assert_eq!(state.route, [next]);

    // An unmoving group must still time out after the turn.
    view.frame += STALL_FRAMES + 30;
    field.issue_orders(&view, &mut state);
    assert_eq!(state.mode, Mode::Retreat);
}

#[test]
fn a_marching_front_can_gain_ground_while_the_middle_stays_put() {
    let field = Field::new();
    let (mut view, mut state) = field.wave(vec![field.enemy(700, "PLANT", (48, 10), 600)]);
    state.route = vec![(10, 50), (48, 50)];
    state.via = Some(state.route[0]);
    state.step = state.route[0];
    state.progress_distance = i32::MAX;
    for (i, unit) in view.own.iter_mut().enumerate() {
        unit.cell = (10, if i < 3 { 26 } else { 16 });
    }
    field.decide(&view, &mut state);
    let initial = state.progress_distance;
    // A fresh rear rank replaces the first. The middle stays at (10, 21).
    for (i, unit) in view.own.iter_mut().enumerate() {
        unit.cell = (10, if i < 3 { 34 } else { 8 });
    }
    view.frame += STALL_FRAMES + 30;
    field.decide(&view, &mut state);
    assert_eq!(state.progress_distance, initial - 8);
    assert_eq!(state.progress_frame, view.frame);
    assert_eq!(state.via, Some((10, 50)));

    view.frame += STALL_FRAMES + 30;
    field.issue_orders(&view, &mut state);
    assert_eq!(state.mode, Mode::Retreat);
}

#[test]
fn scouts_and_aircraft_cannot_claim_progress_for_a_ground_column() {
    let field = Field::new();
    let mut units: Vec<_> = (1..=16).map(|id| field.tank(id)).collect();
    let center = (10, 10);
    let turn = (10, 50);
    let remaining = |units: &[Own]| {
        let group: Vec<_> = units.iter().collect();
        march_remaining(&group, center, (50, 50), &[turn])
    };
    for unit in &mut units {
        unit.cell = center;
    }
    let initial = remaining(&units);
    for unit in &mut units[..3] {
        unit.cell = turn;
    }
    // Three of sixteen is short of a quarter. A flier does not make four.
    units[3].cell = (10, 30);
    units[3].airborne = true;
    assert_eq!(remaining(&units), initial);
    units[3].airborne = false;
    assert_eq!(remaining(&units), initial - 20);
    assert_eq!(remaining(&units[..2]), initial);
}

#[test]
fn fliers_at_the_turn_cannot_lead_tanks_across_a_cliff() {
    let field = cliff_field();
    let turn = (58, 42);
    let next = (46, 10);
    for all_air in [false, true] {
        let (mut view, mut state) = field.wave(vec![field.enemy(700, "PLANT", (12, 10), 600)]);
        state.route = vec![turn, next];
        state.via = Some(turn);
        state.step = turn;
        state.progress_distance = i32::MAX;
        for (i, unit) in view.own.iter_mut().enumerate() {
            unit.cell = if i < 3 { turn } else { (6, 42) };
            if i < 3 || all_air {
                unit.type_id = field.key("JET");
                unit.kind = Kind::Air;
                unit.airborne = true;
            }
        }
        field.decide(&view, &mut state);
        assert_eq!(state.wave.len(), 6);
        assert_eq!(state.via, Some(if all_air { next } else { turn }));
    }
}

#[test]
fn a_posted_tank_crushes_its_current_opponent_without_abandoning_the_post() {
    let mut f = Field::new();
    let target = f
        .sim
        .spawn_object("RIFLE", "Russians", 12, 13, 0, &f.rules)
        .unwrap();
    let tank = f
        .sim
        .spawn_object("TANK", "Americans", 10, 10, 0, &f.rules)
        .unwrap();
    let mut v = huts_view(900, vec![f.tank(tank)], vec![]);
    v.owner = f.key("Americans");
    v.enemies = vec![f.key("Russians")];
    v.own[0].mission = Some(MissionType::AreaGuard);
    v.seen = vec![f.enemy(target, "RIFLE", (12, 13), 100)];
    v.seen[0].kind = Kind::Infantry;
    let check = |f: &Field, v: &View, at, held| {
        let mut state = ArmyState::default();
        let mut orders = Orders::new(v.owner, 900, v.frame);
        if held {
            orders.hold(tank);
        }
        intercept::guard_contact(
            &f.sim,
            &f.rules,
            v,
            &f.profiles,
            &mut state,
            &mut orders,
            &v.own[0],
            at,
            7,
        );
        state.orders.get(&tank).map(|o| (o.kind, o.target))
    };
    assert_eq!(check(&f, &v, (10, 10), false), None);
    assert!(f.sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: tank,
            target_id: target
        },
        Some(&f.rules)
    ));
    assert_eq!(
        check(&f, &v, (10, 10), false),
        Some((CRUSH_MOVE, cell_key((12, 13))))
    );
    assert_eq!(check(&f, &v, (10, 10), true), None);
    assert_eq!(check(&f, &v, (7, 5), false), None);
    v.seen.push(f.enemy(1000, "TOWER", (14, 13), 500));
    assert_eq!(check(&f, &v, (10, 10), false), None);
}

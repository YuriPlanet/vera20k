use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::sim::vera_commander::view::Remembered;

/// A Harrier-like jet that reloads at an airfield, a tank, a power plant and
/// a flak cannon that reaches 8 cells.
const RULES: &str = "\
[AircraftTypes]
0=JET
[VehicleTypes]
0=TANK
1=MINER
2=HEALER
[HEALER]
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=Maverick
SelfHealing=yes
Strength=500
Cost=2000
Speed=6
[InfantryTypes]
0=GI
1=JUMPER
[JUMPER]
Strength=90
Cost=1600
Primary=Maverick
Speed=5
Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}
[BuildingTypes]
0=FLAK
1=POWR
2=REF
3=RIG
4=BATTERY
[BATTERY]
Primary=LongGun
Strength=900
Cost=2000
[LongGun]
Damage=100
ROF=80
Range=15
Warhead=AP
Projectile=Missile
[RIG]
Capturable=yes
NeedsEngineer=yes
ProduceCashAmount=20
Strength=200
Cost=3000
[REF]
Refinery=yes
Strength=1000
Cost=3000
[MINER]
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Harvester=yes
Strength=1000
Cost=1500
[GI]
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
Primary=Maverick
Strength=100
Cost=200
[Warheads]
0=AP
1=FlakWH
[JET]
Strength=200
Cost=1200
Ammo=3
AirportBound=yes
Speed=14
Armor=light
Primary=Maverick
[TANK]
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Strength=300
Cost=800
Speed=6
Armor=heavy
Primary=Maverick
[POWR]
Strength=750
Cost=800
[FLAK]
Strength=900
Cost=1000
IsBaseDefense=yes
Primary=FlakGun
[Maverick]
Damage=100
ROF=30
Range=7
Warhead=AP
Projectile=Missile
[FlakGun]
Damage=60
ROF=10
Range=8
Warhead=FlakWH
Projectile=FlakProj
[Missile]
AG=yes
[FlakProj]
AA=yes
AG=no
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[FlakWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

/// Where the flak cannon stands in the arenas below, and how near a way
/// may pass it: its reach.
const FLAK: (u16, u16) = (55, 55);
const FLAK_REACH: f64 = 8.0;

struct Arena {
    rules: RuleSet,
    sim: Simulation,
    profiles: Profiles,
    view: View,
    memory: Memory,
}

fn arena(jets: &[(u64, (u16, u16))]) -> Arena {
    let rules = RuleSet::from_ini(&IniFile::from_str(RULES)).unwrap();
    let mut sim = Simulation::with_seed(5);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let jet = sim.interner().get("JET").unwrap();
    let own = jets
        .iter()
        .map(|&(id, cell)| Own {
            id,
            type_id: jet,
            kind: Kind::Air,
            cell,
            hp: 200,
            mission: None,
            in_team: false,
            category: EntityCategory::Aircraft,
            ammo_full: true,
            airborne: false,
            on_bridge: false,
            passengers: 0,
            cargo: Vec::new(),
            docked: false,
            deployed: false,
            deploy_transitioning: false,
            disguised_as_enemy: false,
            invulnerable: false,
        })
        .collect();
    let view = View {
        formation: Default::default(),
        frame: 300,
        owner: InternedId::default(),
        enemies: Vec::new(),
        own,
        allies: Vec::new(),
        seen: Vec::new(),
        base_center: (10, 10),
        starts: Vec::new(),
        map_size: (120, 120),
        tech: Vec::new(),
        neutral_garrisons: Vec::new(),
        huts: Vec::new(),
    };
    Arena {
        rules,
        sim,
        profiles,
        view,
        memory: Memory::default(),
    }
}

#[test]
fn an_untagged_gun_needs_a_full_strike_only_while_it_outranges_the_column() {
    let mut a = arena(&[(1, (10,10)), (2, (11,10)), (3, (12,10))]);
    a.sees(50, "BATTERY", (35, 30));
    let mut tank = a.view.own[0].clone();
    tank.cell = (24,30);
    tank.kind = Kind::Vehicle;
    tank.type_id = a.sim.interner().get("TANK").unwrap();
    tank.id = 4;
    a.view.own.push(tank);
    let target = &a.view.seen[0];
    assert_eq!(target.kind, Kind::Building);
    let gun = a.profiles.get(target.type_id).unwrap();
    let jet = a.profiles.get(a.view.own[0].type_id).unwrap();
    assert_eq!(jet.direct_hit[gun.armor], 100);
    assert_eq!(jet.direct_load[gun.armor], 300);
    assert!(blocks_advance(&a.view, &a.profiles, target, gun, 600));
    assert!(!blocks_advance(&a.view, &a.profiles, target, gun, 300));
    let need = |v: &View| super::super::super::national::shortfall(&a.sim, &a.rules, v, &a.profiles);
    assert_eq!(need(&a.view), None);
    a.view.own.remove(0);
    assert_eq!(need(&a.view), Some(gun.armor));
    a.view.own.last_mut().unwrap().cell = (10, 10);
    assert_eq!(need(&a.view), None);
}

fn air_routes() -> BrainTuning {
    BrainTuning {
        air_routes: true,
        ..BrainTuning::default()
    }
}

impl Arena {
    /// An enemy `name` at `cell`, in sight.
    fn sees(&mut self, id: u64, name: &str, cell: (u16, u16)) {
        let type_id = self.sim.interner().get(name).unwrap();
        let profile = self.profiles.get(type_id).unwrap();
        let seen = Seen {
            id,
            owner: self.sim.intern("Enemy"),
            type_id,
            kind: profile.kind,
            cell,
            hp: profile.hp,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        };
        self.remember(&seen, profile.kind.building());
        self.view.seen.push(seen);
    }

    /// A flak cannon at `cell` it saw once and remembers.
    fn flak(&mut self, id: u64, cell: (u16, u16)) {
        let type_id = self.sim.interner().get("FLAK").unwrap();
        let seen = Seen {
            id,
            owner: self.sim.intern("Enemy"),
            type_id,
            kind: Kind::Defense,
            cell,
            hp: 900,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        };
        self.remember(&seen, true);
    }

    fn remember(&mut self, seen: &Seen, building: bool) {
        self.memory.objects.insert(
            seen.id,
            Remembered {
                owner: seen.owner,
                type_id: seen.type_id,
                cell: seen.cell,
                hp: seen.hp,
                seen: 300,
                building,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }

    /// One think's strike orders.
    fn strike(&self, tuning: &BrainTuning, state: &mut ArmyState) -> Vec<Command> {
        let dangers = Dangers::new(&self.view, &self.memory, &self.profiles, &[]);
        let frame = self.view.frame;
        let mut orders = Orders::new(self.view.owner, u64::from(frame), frame);
        let strike: Vec<&Own> = self.view.own.iter().collect();
        super::super::strike_air(
            &self.sim,
            &self.rules,
            &self.view,
            &self.memory,
            &self.profiles,
            tuning,
            state,
            &mut orders,
            &strike,
            &[],
            Some(&dangers),
            &mut Vec::new(),
        );
        if tuning.next_gen {
            bridges::protect_recapture(&self.sim,&self.rules,&self.view,&self.profiles,state,&mut orders);
        }
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|envelope| envelope.payload)
            .collect()
    }

    /// The next think, 30 frames on, with every jet where `place` puts it.
    fn next_think(&mut self, place: impl Fn(&mut Own)) {
        self.view.frame += 30;
        for jet in &mut self.view.own {
            place(jet);
        }
    }
}

/// The cell each of `commands` sends a jet to, if all are moves.
fn moves(commands: &[Command]) -> Option<Vec<(u16, u16)>> {
    commands
        .iter()
        .map(|command| match command {
            Command::Move {
                target_rx,
                target_ry,
                ..
            } => Some((*target_rx, *target_ry)),
            _ => None,
        })
        .collect()
}

/// The least distance, in cells, from `cell` to the lines along `points`.
fn nearest_pass(cell: (u16, u16), points: &[(u16, u16)]) -> f64 {
    let point = |c: (u16, u16)| (f64::from(c.0), f64::from(c.1));
    let (px, py) = point(cell);
    let mut best = f64::MAX;
    for pair in points.windows(2) {
        let ((ax, ay), (bx, by)) = (point(pair[0]), point(pair[1]));
        let (dx, dy) = (bx - ax, by - ay);
        let length = dx * dx + dy * dy;
        let t = if length > 0.0 {
            (((px - ax) * dx + (py - ay) * dy) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (cx, cy) = (ax + t * dx, ay + t * dy);
        best = best.min(((px - cx).powi(2) + (py - cy).powi(2)).sqrt());
    }
    best
}

/// Two jets strike a power plant behind a flak cannon that stands on the straight
/// way: out by turns around the flak, at the plant once near it, and, once
/// they fired, home around the flak again; at the last turn before home
/// the commander lets them be. A save taken in flight flies on the same.
/// Without `AirRoutes=` they go at the plant straight away.
#[test]
fn a_strike_flies_out_and_home_around_the_flak_over_the_straight_way() {
    let mut arena = arena(&[(1, (10, 10)), (2, (11, 10))]);
    arena.sees(50, "POWR", (100, 100));
    arena.flak(60, FLAK);
    assert!(nearest_pass(FLAK, &[(10, 10), (100, 100)]) < FLAK_REACH);

    let mut state = ArmyState::default();
    let first = arena.strike(&air_routes(), &mut state);
    assert_eq!(state.strike_target, Some(50));
    let turns = moves(&first).unwrap_or_else(|| panic!("{first:?}"));
    assert_eq!(turns.len(), 2, "{first:?}");
    assert_eq!(turns[0], turns[1]);
    // Out: each think the jets fly on to the turn they were sent to.
    let mut out = vec![(10, 10), turns[0]];
    let mut attacked = false;
    for _ in 0..20 {
        let reached = *out.last().unwrap();
        arena.next_think(|jet| {
            jet.cell = reached;
            jet.airborne = true;
            jet.mission = Some(MissionType::Move);
        });
        let sent = arena.strike(&air_routes(), &mut state);
        if sent
            .iter()
            .all(|command| matches!(command, Command::Attack { target_id: 50, .. }))
            && sent.len() == 2
        {
            attacked = true;
            break;
        }
        // A save in flight: the loaded commander gives the same orders.
        let mut loaded: ArmyState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        let mut kept = state.clone();
        assert_eq!(
            arena.strike(&air_routes(), &mut loaded),
            arena.strike(&air_routes(), &mut kept)
        );
        let turn = moves(&sent).unwrap_or_else(|| panic!("{sent:?}"))[0];
        out.push(turn);
    }
    assert!(attacked, "{out:?}");
    // The way out has turns of its own after the first: the jets are led
    // from turn to turn, not sent at the plant from the first.
    assert!(out.len() > 2, "{out:?}");
    out.push((100, 100));
    assert!(nearest_pass(FLAK, &out) > FLAK_REACH, "{out:?}");

    // On its attack run the engine leads it.
    arena.next_think(|jet| {
        jet.cell = (100, 100);
        jet.mission = Some(MissionType::Attack);
        jet.ammo_full = false;
    });
    assert!(arena.strike(&air_routes(), &mut state).is_empty());

    // Fired: the engine sends it home; the commander takes it home by turns.
    let mut back = vec![(100, 100)];
    let mut released = false;
    for _ in 0..20 {
        let reached = *back.last().unwrap();
        arena.next_think(|jet| {
            jet.cell = reached;
            jet.mission = Some(MissionType::Enter);
        });
        let sent = arena.strike(&air_routes(), &mut state);
        if sent.is_empty() {
            released = true;
            break;
        }
        back.push(moves(&sent).unwrap_or_else(|| panic!("{sent:?}"))[0]);
    }
    assert!(released, "{back:?}");
    assert!(back.len() > 1, "{back:?}");
    back.push(arena.view.base_center);
    assert!(nearest_pass(FLAK, &back) > FLAK_REACH, "{back:?}");

    // Without AirRoutes= they go at the plant straight away.
    let mut arena_off = self::arena(&[(1, (10, 10)), (2, (11, 10))]);
    arena_off.sees(50, "POWR", (100, 100));
    arena_off.flak(60, FLAK);
    let mut state = ArmyState::default();
    let sent = arena_off.strike(&BrainTuning::default(), &mut state);
    assert_eq!(sent.len(), 2);
    assert!(
        sent.iter()
            .all(|command| matches!(command, Command::Attack { target_id: 50, .. }))
    );
}

#[test]
fn a_strike_leaves_a_target_whose_flak_costs_more_than_it_breaks() {
    let mut arena = arena(&[(1, (10, 10)), (2, (11, 10))]);
    // A power plant worth more than the tank, ringed by flak.
    arena.sees(50, "POWR", (60, 20));
    for (id, cell) in [
        (60, (57, 20)),
        (61, (63, 20)),
        (62, (60, 17)),
        (63, (60, 23)),
    ] {
        arena.flak(id, cell);
    }
    let mut state = ArmyState::default();
    // Nothing pays: the jets stay home.
    assert!(arena.strike(&air_routes(), &mut state).is_empty());
    assert_eq!(state.strike_target, None);
    // A tank in the open pays: they go for it, not for the plant.
    arena.sees(51, "TANK", (20, 60));
    arena.strike(&air_routes(), &mut state);
    assert_eq!(state.strike_target, Some(51));
}

/// With flak on the straight line, a next-gen strike goes around it.
#[test]
fn next_gen_routes_to_a_tank_around_another_opponents_flak() {
    let mut a = arena(&[(1, (10, 10)), (2, (11, 10))]);
    a.sees(50, "TANK", (70, 70));
    let other = a.sim.intern("Other");
    for (id, cell) in [(60, (30, 30)), (61, (40, 40)), (62, (50, 50))] {
        a.flak(id, cell);
        a.memory.objects.get_mut(&id).unwrap().owner = other;
    }
    let mut state = ArmyState::default();
    let sent = a.strike(&BrainTuning { next_gen: true, ..air_routes() }, &mut state);
    assert_eq!(state.strike_target, Some(50));
    assert_eq!(moves(&sent).unwrap().len(), 2);
}

/// A unit moves: the jets are sent at it straight away, as the engine
/// follows it, and the flak on the straight line counts in the loss.
#[test]
fn a_strike_on_a_unit_goes_straight_and_counts_the_flak_on_the_line() {
    let mut arena = arena(&[(1, (10, 10)), (2, (11, 10))]);
    arena.sees(50, "TANK", (70, 70));
    let mut state = ArmyState::default();
    let sent = arena.strike(&air_routes(), &mut state);
    assert_eq!(sent.len(), 2);
    assert!(
        sent.iter()
            .all(|command| matches!(command, Command::Attack { target_id: 50, .. })),
        "{sent:?}"
    );
    // Flak along the straight line, none by the tank: it no longer pays.
    for (id, cell) in [(60, (30, 30)), (61, (40, 40)), (62, (50, 50))] {
        arena.flak(id, cell);
    }
    let mut state = ArmyState::default();
    assert!(arena.strike(&air_routes(), &mut state).is_empty());
    assert_eq!(state.strike_target, None);
}

#[test]
fn a_strike_weighs_the_way_out_twice_and_the_fire_over_the_target_once() {
    // Half its health lost on the way out: half the strike gets there, and
    // the way home costs as much again; over the target another tenth.
    let (gain, loss, damage) = weigh(1000, 300, 300, 2400, 500, 100);
    assert_eq!(gain, broken(1000, 150, 300));
    assert_eq!(loss, 2400 * 1000 / 1000);
    assert_eq!(damage, 150);
    let (_, loss, _) = weigh(1000, 300, 300, 2400, 200, 100);
    assert_eq!(loss, 2400 * 500 / 1000);
    // No fire anywhere: the whole strike gets there and nothing is lost.
    assert_eq!(weigh(1000, 300, 300, 2400, 0, 0), (1500, 0, 300));
}

/// A jet in the air at (66, 66) with its ammunition whole.
fn in_the_air() -> (Arena, ArmyState) {
    let mut arena = arena(&[(1, (66, 66))]);
    arena.view.own[0].airborne = true;
    arena.view.own[0].mission = Some(MissionType::Move);
    let state = ArmyState {
        strike_target: Some(50),
        ..ArmyState::default()
    };
    (arena, state)
}

#[test]
fn the_leg_of_a_jet_in_the_air_follows_from_what_the_save_holds() {
    let (arena, mut state) = in_the_air();
    let jet = arena.view.own[0].clone();
    assert_eq!(leg(&state, &jet, Some(50), true), FlightLeg::Out);
    // No strike under way, or its target lost.
    assert_eq!(leg(&state, &jet, None, true), FlightLeg::Home);
    assert_eq!(leg(&state, &jet, Some(50), false), FlightLeg::CalledOff);
    // It fired, or it is on its attack run.
    let fired = Own {
        ammo_full: false,
        ..jet.clone()
    };
    assert_eq!(leg(&state, &fired, Some(50), true), FlightLeg::Home);
    let attacking = Own {
        mission: Some(MissionType::Attack),
        ..fired.clone()
    };
    assert_eq!(
        leg(&state, &attacking, Some(50), true),
        FlightLeg::Attacking
    );
    // Sent at the target, it is no longer attacking and has not fired.
    state.orders.insert(
        1,
        LastOrder {
            kind: ATTACK,
            target: 50,
            frame: 270,
        },
    );
    assert_eq!(leg(&state, &jet, Some(50), true), FlightLeg::CalledOff);
    // Sent at another target before: this strike is new to it.
    assert_eq!(leg(&state, &jet, Some(51), true), FlightLeg::Out);
}

#[test]
fn a_jet_does_not_attack_a_unit_it_only_remembers() {
    // A tank out of sight, 8 cells off: the strike is called off and the
    // jet flies home instead of being sent at it, which would have it
    // follow the tank through the fog.
    let (mut arena, mut state) = in_the_air();
    arena.sees(50, "TANK", (72, 72));
    arena.view.seen.clear();
    let sent = arena.strike(&air_routes(), &mut state);
    assert_eq!(state.strike_target, None);
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, Command::Attack { .. })),
        "{sent:?}"
    );
    // A building stays where it was seen: the jet strikes it.
    let (mut arena, mut state) = in_the_air();
    arena.sees(50, "POWR", (72, 72));
    arena.view.seen.clear();
    let sent = arena.strike(&air_routes(), &mut state);
    assert_eq!(state.strike_target, Some(50));
    assert!(
        matches!(
            sent[..],
            [Command::Attack {
                attacker_id: 1,
                target_id: 50
            }]
        ),
        "{sent:?}"
    );
}

#[test]
fn a_jet_whose_move_ended_short_of_its_turn_is_sent_on_again() {
    // Its move over, heading for its airfield, 10 cells short of the turn
    // it was sent to on the last think: the same move again.
    let mut arena = arena(&[(1, (30, 10))]);
    arena.sees(50, "POWR", (110, 10));
    arena.flak(60, (60, 12));
    arena.view.own[0].airborne = true;
    arena.view.own[0].mission = Some(MissionType::Enter);
    let mut state = ArmyState {
        strike_target: Some(50),
        ..ArmyState::default()
    };
    let turn = {
        let mut probe = state.clone();
        let sent = arena.strike(&air_routes(), &mut probe);
        moves(&sent).unwrap_or_else(|| panic!("{sent:?}"))[0]
    };
    let mut sent_before = Orders::new(arena.view.owner, 270, 270);
    sent_before.move_to(&mut state, &[&arena.view.own[0]], turn);
    let sent = arena.strike(&air_routes(), &mut state);
    assert_eq!(moves(&sent), Some(vec![turn]), "{sent:?}");
    // On its way there, the move is not sent twice.
    arena.view.own[0].mission = Some(MissionType::Move);
    assert!(arena.strike(&air_routes(), &mut state).is_empty());
}

/// With both `AirRoutes=` and `AirLessons=` on, routed strikes record
/// `STRIKE_ATTACK` (so `note_strike_losses` tracks them), `leg` recognizes
/// `STRIKE_ATTACK` when aborted, and `plan` respects loss marks, all-ready
/// holds, and own-building splash margins.
#[test]
fn air_routes_and_air_lessons_work_together() {
    let both = BrainTuning {
        air_routes: true,
        air_lessons: true,
        ..BrainTuning::default()
    };

    // 1. Direct launch records STRIKE_ATTACK, and `leg` treats it as CalledOff
    // if the jet stops attacking with full ammo.
    let mut arena = arena(&[(1, (10, 10)), (2, (11, 10))]);
    arena.sees(50, "TANK", (40, 40));
    let mut state = ArmyState::default();
    let sent = arena.strike(&both, &mut state);
    assert_eq!(sent.len(), 2);
    assert_eq!(state.orders.get(&1).map(|o| o.kind), Some(STRIKE_ATTACK));
    let mut jet = arena.view.own[0].clone();
    jet.airborne = true;
    jet.mission = Some(MissionType::Move);
    assert_eq!(leg(&state, &jet, Some(50), true), FlightLeg::CalledOff);

    // 2. Final attack run from `fly` also records STRIKE_ATTACK.
    let (mut air_arena, mut air_state) = in_the_air();
    air_arena.sees(50, "POWR", (72, 72));
    air_arena.view.seen.clear();
    let sent = air_arena.strike(&both, &mut air_state);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        air_state.orders.get(&1).map(|o| o.kind),
        Some(STRIKE_ATTACK)
    );

    // 3. A recent loss mark spares nearby targets and holds back partial
    // readiness until all strike aircraft are ready.
    let mut marked = super::tests::arena(&[(1, (10, 10)), (2, (11, 10))]);
    marked.sees(50, "POWR", (70, 70));
    marked.sees(51, "POWR", (20, 90));
    let mut state = ArmyState::default();
    state.drop_fails.push(((70, 70), 250));
    // Partial readiness (1 airborne, 1 ready): holds back while marked.
    marked.view.own[1].airborne = true;
    assert!(marked.strike(&both, &mut state).is_empty());
    // All ready: skips the marked target (50) and strikes the clear one (51).
    marked.view.own[1].airborne = false;
    marked.strike(&both, &mut state);
    assert_eq!(state.strike_target, Some(51));

    // 4. A target beside an own building is spared when `AirLessons=` is on.
    let mut close = super::tests::arena(&[(1, (10, 10)), (2, (11, 10))]);
    let powr = close.sim.interner().get("POWR").unwrap();
    close.view.own.push(Own {
        id: 99,
        type_id: powr,
        kind: Kind::Building,
        cell: (40, 40),
        hp: 750,
        mission: None,
        in_team: false,
        category: EntityCategory::Structure,
        ammo_full: true,
        airborne: false,
        on_bridge: false,
        passengers: 0,
        cargo: Vec::new(),
        docked: false,
        deployed: false,
        deploy_transitioning: false,
        disguised_as_enemy: false,
        invulnerable: false,
    });
    close.sees(50, "TANK", (41, 40));
    let mut state = ArmyState::default();
    assert!(close.strike(&both, &mut state).is_empty());
}

/// With `AirRoutes=` and `AirLessons=` both on, routed outbound and return
/// legs record `STRIKE_MOVE`, so `note_strike_losses` marks the target if a
/// jet is lost mid-flight while the target still stands, ignores losses when
/// the target was destroyed, and clears stale `STRIKE_MOVE` once landed.
#[test]
fn routed_strike_losses_on_waypoint_legs_are_tracked_by_air_lessons() {
    let both = BrainTuning {
        air_routes: true,
        air_lessons: true,
        ..BrainTuning::default()
    };
    let mut arena = arena(&[(1, (10, 10)), (2, (11, 10))]);
    arena.sees(50, "POWR", (100, 100));
    arena.flak(60, FLAK);
    let mut state = ArmyState::default();
    let first = arena.strike(&both, &mut state);
    assert!(moves(&first).is_some(), "expected routed launch: {first:?}");
    assert_eq!(state.orders.get(&1).map(|o| o.kind), Some(STRIKE_MOVE));
    assert_eq!(state.orders.get(&2).map(|o| o.kind), Some(STRIKE_MOVE));

    // Jet 2 dies on the outbound routed leg while target 50 still stands.
    arena.view.frame += 30;
    arena.view.own.retain(|u| u.id != 2);
    strikes::note_strike_losses(
        &arena.view,
        &arena.memory,
        &both,
        &mut state,
        &mut Vec::new(),
    );
    assert_eq!(state.drop_fails.len(), 1);
    assert_eq!(state.drop_fails[0].0, (100, 100));

    // Jet 1 fires, heads home on a routed return leg (`STRIKE_MOVE`), and dies
    // before target 50 is destroyed: also counted.
    state.orders.retain(|id, _| *id == 1);
    arena.view.own[0].cell = (95, 95);
    arena.view.own[0].airborne = true;
    arena.view.own[0].ammo_full = false;
    arena.view.own[0].mission = Some(MissionType::Move);
    let ret = arena.strike(&both, &mut state);
    assert!(moves(&ret).is_some(), "expected routed return: {ret:?}");
    assert_eq!(state.orders.get(&1).map(|o| o.kind), Some(STRIKE_MOVE));
    arena.view.frame += 30;
    arena.view.own.clear();
    strikes::note_strike_losses(
        &arena.view,
        &arena.memory,
        &both,
        &mut state,
        &mut Vec::new(),
    );
    assert_eq!(state.drop_fails.len(), 2);

    // Once a jet lands and 60+ frames pass, stale `STRIKE_MOVE` is cleared so a
    // later airfield loss is not counted against a future strike.
    let mut landed = super::tests::arena(&[(1, (10, 10))]);
    landed.view.frame = 500;
    let mut landed_state = ArmyState {
        strike_target: Some(50),
        ..ArmyState::default()
    };
    landed_state.orders.insert(
        1,
        LastOrder {
            kind: STRIKE_MOVE,
            target: 0,
            frame: 400,
        },
    );
    landed.strike(&both, &mut landed_state);
    assert!(landed_state.orders.get(&1).is_none());
}

#[test]
fn strikes_prefer_a_kill_even_when_miners_would_fill_the_route_shortlist() {
    for air_routes in [false, true] {
        let tuning = BrainTuning {
            air_routes,
            ..Default::default()
        };
        for name in ["TANK", "GI", "POWR"] {
            let mut a = arena(&[(1, (40, 40))]);
            for i in 0..PLAN_TARGETS {
                a.sees(10 + i as u64, "MINER", (44, 44 + i as u16));
            }
            a.sees(30, "REF", (45, 45));
            a.sees(31, name, (65, 65));
            let target = a.view.seen.last_mut().unwrap();
            target.hp = target.hp.min(300);
            let mut state = ArmyState::default();
            a.strike(&tuning, &mut state);
            assert_eq!(state.strike_target, Some(31), "{name} routes={air_routes}");
            // Even a cheap infantry kill beats a wounded miner or refinery.
            for economic in &mut a.view.seen[..=PLAN_TARGETS] {
                economic.hp = 300;
            }
            let mut state = ArmyState::default();
            a.strike(&tuning, &mut state);
            assert_eq!(state.strike_target, Some(31), "{name} routes={air_routes}");
            a.view.seen.last_mut().unwrap().invulnerable = true;
            let mut state = ArmyState::default();
            a.strike(&tuning, &mut state);
            assert!(state.strike_target.is_some_and(|id| id != 31));
        }
    }
}

#[test]
fn independent_flights_wait_for_pairs_and_share_kills() {
    for air_routes in [true, false] {
        let tuning = BrainTuning {
            next_gen: true,
            air_routes,
            ..Default::default()
        };
        let mut a = arena(&[(1, (40, 40)), (2, (40, 41)), (3, (41, 40)), (4, (41, 41))]);
        for i in 0..4 {
            a.sees(10 + i, "TANK", (50, 51 + i as u16));
        }
        let targets = |a: &Arena| {
            let mut ids: Vec<_> = a
                .strike(&tuning, &mut ArmyState::default())
                .into_iter()
                .filter_map(|c| {
                    if let Command::Attack { target_id, .. } = c {
                        Some(target_id)
                    } else {
                        None
                    }
                })
                .collect();
            ids.sort();
            ids
        };
        assert_eq!(targets(&a), [10, 11, 12, 13]);
        for jet in &mut a.view.own[1..] {
            jet.ammo_full = false;
        }
        assert_eq!(targets(&a), [10]);
        for target in &mut a.view.seen {
            target.hp = 500;
        }
        assert!(targets(&a).is_empty());
        for jet in &mut a.view.own {
            jet.ammo_full = true;
        }
        assert_eq!(targets(&a), [10, 10, 11, 11]);
        a.view.own.truncate(1);
        assert_eq!(targets(&a), [10]);
    }
}

#[test]
fn a_remaining_jet_waits_for_help_after_a_lethal_split() {
    for air_routes in [false, true] {
        let tuning = BrainTuning {
            next_gen: true,
            group_forces: true,
            air_routes,
            ..Default::default()
        };
        let mut a = arena(&[(1, (40, 40)), (2, (41, 40))]);
        a.sees(10, "TANK", (45, 40));
        a.sees(11, "TANK", (65, 40));
        a.view.seen[0].hp = 300;
        a.view.seen[1].hp = 500;
        let targets: Vec<_> = a.strike(&tuning, &mut ArmyState::default()).into_iter()
            .filter_map(|order| match order {
                Command::Attack { target_id, .. } => Some(target_id),
                _ => None,
            }).collect();
        assert_eq!(targets, [10]);
    }
}

#[test]
fn cancelled_split_jet_keeps_its_own_target_on_the_way_home() {
    let mut a = arena(&[(1, (10, 10)), (2, (11, 10))]);
    a.sees(50, "TANK", (100, 100));
    a.sees(51, "TANK", (101, 100));
    let tuning = BrainTuning {
        next_gen: true,
        air_lessons: true,
        ..air_routes()
    };
    let mut state = ArmyState::default();
    a.strike(&tuning, &mut state);
    assert_eq!(state.orders[&1].target, 50);
    assert_eq!(state.strike_target, Some(51));
    a.flak(60, FLAK);
    a.next_think(|jet| {
        jet.cell = (100, 100);
        jet.airborne = true;
        jet.mission = (jet.id == 2).then_some(MissionType::Attack);
    });
    let home = a.strike(&tuning, &mut state);
    assert!(!home.is_empty() && moves(&home).is_some(), "{home:?}");
    assert_eq!(state.orders[&1].target, 50);
    a.next_think(|_| {});
    assert!(moves(&a.strike(&tuning, &mut state)).is_some());
    assert_eq!(state.orders[&1].target, 50);
    assert_eq!(state.strike_target, Some(51));

    // Destroying a reloading jet at its pad cannot mark a cancelled target.
    a.next_think(|jet| {
        if jet.id == 1 {
            jet.airborne = false;
            jet.ammo_full = false;
            jet.mission = Some(MissionType::Sleep);
        }
    });
    strikes::note_strike_losses(&a.view, &a.memory, &tuning, &mut state, &mut Vec::new());
    assert!(!state.orders.contains_key(&1));
    a.view.own.retain(|jet| jet.id != 1);
    strikes::note_strike_losses(&a.view, &a.memory, &tuning, &mut state, &mut Vec::new());
    assert!(state.drop_fails.is_empty());
}

#[test]
fn a_partial_strike_prefers_damage_that_sticks_for_the_second_trip() {
    for air_routes in [false, true] {
        let mut a = arena(&[(1, (40, 40))]);
        a.sees(10, "HEALER", (50, 50));
        a.sees(11, "TANK", (50, 51));
        a.view.seen[1].hp = 500;
        let tuning = BrainTuning {
            next_gen: true,
            air_routes,
            ..Default::default()
        };
        let mut state = ArmyState::default();
        a.strike(&tuning, &mut state);
        assert_eq!(state.strike_target, Some(11));
        a.view.seen[1].hp = 200;
        a.next_think(|_| {});
        a.strike(&tuning, &mut state);
        assert_eq!(state.strike_target, Some(11));
    }
}

#[test]
fn spy_cover_waits_for_one_live_guard_and_enters_only_after_clearance() {
    use super::super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let mut ini = clear_ground_ini(RULES);
    ini.merge(&IniFile::from_str("[Countries]\n0=Americans\n1=Russians\n\
        [InfantryTypes]\n1=SCOUT\n2=PATROL\n\
        [SCOUT]\nStrength=90\nSpeed=5\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\n\
        [PATROL]\nGuardRange=5\nStrength=100\nSpeed=6\nCost=100\nDetectDisguise=yes\nPrimary=Maverick\n\
        [BuildingTypes]\n3=FACTORY\n[FACTORY]\nCost=2000\nStrength=900\nSpyable=yes\nFactory=UnitType\n"));
    ini.merge(&IniFile::from_str(
        "[BuildingTypes]\n4=WATCH\n[WATCH]\nStrength=900\nCost=400\nIsBaseDefense=yes\nPrimary=WarningShot\n\
         [WarningShot]\nDamage=1\nROF=100\nRange=8\nWarhead=FlakWH\nProjectile=FlakProj\n",
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let p = Profiles::new(sim.interner(), &rules);
    let id = |name| sim.interner().get(name).unwrap();
    let spy = Own {
        kind: Kind::Infantry,
        type_id: id("SCOUT"),
        disguised_as_enemy: true,
        ..engineer_at(2, (22, 30))
    };
    let jet = Own {
        type_id: id("JET"),
        cell: (12, 30),
        ..arena(&[(1, (12, 30))]).view.own[0].clone()
    };
    let mut v = huts_view(300, vec![jet, spy], vec![]);
    v.owner = id("Americans");
    v.map_size = (64, 64);
    v.enemies = vec![id("Russians")];
    let factory = Seen {
        id: 50,
        cell: (36, 30),
        owner: id("Russians"),
        kind: Kind::Building,
        type_id: id("FACTORY"),
        hp: 900,
        cargo: vec![],
        invulnerable: false,
        on_bridge: false,
    };
    let sentry = Seen {
        id: 51,
        cell: (34, 30),
        kind: Kind::Infantry,
        type_id: id("PATROL"),
        hp: 100,
        ..factory.clone()
    };
    v.seen = vec![
        factory.clone(),
        sentry.clone(),
        Seen {
            id: 52,
            cell: (17, 20),
            kind: Kind::Vehicle,
            type_id: id("TANK"),
            hp: 200,
            ..factory.clone()
        },
    ];
    let t = BrainTuning {
        next_gen: true,
        multi_tactics: true,
        routes: true,
        air_routes: true,
        ..Default::default()
    };
    let run = |view: &View, mut s: ArmyState| {
        let mut o = Orders::new(view.owner, 300, 300);
        let mem = Memory::default();
        tactics::manage_spies(
            &sim,
            &rules,
            view,
            &mem,
            &p,
            &t,
            &mut s,
            &mut o,
            &[(50, factory.cell, factory.type_id)],
            &mut vec![],
        );
        let request = o.spy_cover.get(&51) == Some(&1);
        let danger = Dangers::new(view, &mem, &p, &[]);
        strike_air(
            &sim,
            &rules,
            view,
            &mem,
            &p,
            &t,
            &mut s,
            &mut o,
            &[&view.own[0]],
            &[],
            Some(&danger),
            &mut vec![],
        );
        let result = (
            request,
            s.orders.get(&1).map(|x| x.target),
            o.groups()
                .iter()
                .flatten()
                .find_map(|cmd| match cmd.payload {
                    Command::CaptureBuilding {
                        engineer_id: 2,
                        target_building_id,
                    } => Some(target_building_id),
                    _ => None,
                }),
        );
        (result,s)
    };
    let decide=|v:&View|run(v,ArmyState::default()).0;
    assert_eq!(decide(&v), (true, Some(51), None));
    v.own[1].cell = (13, 30);
    let (first,s)=run(&v,ArmyState::default());
    assert_eq!(first,(false,None,None));
    let post=s.orders[&2].target;
    v.own[0].ammo_full=false;
    v.frame+=30;
    let (_,s)=run(&v,s);
    assert_eq!(s.orders[&2].target,post);
    v.own[0].ammo_full=true;
    v.own[1].cell = (22, 30);
    v.own[0].ammo_full = false;
    assert!(!decide(&v).0);
    v.own[0].ammo_full = true;
    v.seen.push(Seen {
        id: 54,
        cell: (34, 32),
        kind: Kind::Defense,
        type_id: id("FLAK"),
        ..factory.clone()
    });
    assert!(!decide(&v).0);
    v.seen.last_mut().unwrap().type_id = id("WATCH");
    assert_eq!(decide(&v), (true, Some(51), None));
    v.seen.pop();
    v.seen[1].hp = 1000;
    assert!(!decide(&v).0);
    v.seen[1].hp = 100;
    v.seen.push(Seen { id: 53, ..sentry });
    assert!(!decide(&v).0);
    v.seen.pop();
    v.seen.remove(1);
    assert_eq!(decide(&v).2, Some(50));
}

#[test]
fn a_reserved_site_recalls_the_flight_without_a_second_stop() {
    for air_routes in [false, true] {
        let mut a=arena(&[(1,(40,40))]);
        a.sees(50,"RIG",(50,50));
        let tuning=BrainTuning {next_gen:true,air_lessons:true,air_routes,..Default::default()};
        let mut state=ArmyState::default();
        let trip=crate::sim::commander_state::TechRide {carrier:12,engineer:13,target:50,since:300,loaded:true,returning:false};
        state.tech_ride=Some(trip);
        assert!(a.strike(&tuning,&mut state).is_empty());
        state.tech_ride=None;
        a.strike(&tuning,&mut state);
        assert_eq!(state.orders[&1].target,50);
        a.next_think(|jet| {
            jet.cell=(45,45);
            jet.airborne=true;
            jet.mission=Some(MissionType::Attack);
        });
        state.tech_ride=Some(trip);
        let recall=a.strike(&tuning,&mut state);
        assert!(!recall.is_empty() && moves(&recall).is_some(),"{recall:?}");
        assert!(!recall.iter().any(|command|matches!(command,Command::Stop{..})));
        a.next_think(|jet| jet.mission=Some(MissionType::Move));
        let recall=a.strike(&tuning,&mut state);
        assert!(!recall.iter().any(|command|matches!(command,Command::Stop{..})));
    }
}

#[test]
fn armed_jet_can_finish_a_nearby_target_after_losing_contact() {
    let mut a = arena(&[(1, (10, 10))]);
    let tuning = BrainTuning { next_gen: true, air_lessons: true, ..air_routes() };
    let mut state = ArmyState::default();
    a.sees(50, "TANK", (75, 75));
    a.strike(&tuning, &mut state);
    assert_eq!(state.orders[&1].target, 50);
    a.view.seen.clear();
    a.memory.objects.clear();
    a.next_think(|jet| {
        jet.cell = (70, 70);
        jet.airborne = true;
        jet.mission = Some(MissionType::Enter);
    });
    a.sees(51, "TANK", (95, 95));
    a.sees(52, "GI", (71, 73));
    a.strike(&tuning, &mut state);
    assert_eq!(state.orders[&1].target, 52);
}

#[test]
fn an_armed_return_can_divert_after_the_engine_drops_a_visible_target() {
    let mut a = arena(&[(1, (10, 10))]);
    let tuning = BrainTuning { next_gen: true, air_lessons: true, ..air_routes() };
    let mut state = ArmyState::default();
    a.sees(50, "TANK", (75, 75));
    a.strike(&tuning, &mut state);
    assert_eq!(state.orders[&1].target, 50);
    a.next_think(|jet| {
        jet.cell = (70, 70);
        jet.airborne = true;
        jet.mission = Some(MissionType::Enter);
    });
    a.sees(52, "GI", (71, 73));
    a.strike(&tuning, &mut state);
    assert_eq!(state.orders[&1].target, 52);
}

#[test]
fn a_teleporter_is_only_intercepted_locally() {
    for (cell, expected) in [((80, 70), None), ((14, 12), Some(50))] {
        let mut a = arena(&[(1, (10, 10))]);
        a.sees(50, "JUMPER", cell);
        let mut state = ArmyState::default();
        a.strike(&BrainTuning { next_gen: true, ..air_routes() }, &mut state);
        assert_eq!(state.strike_target, expected);
    }
}


#[test]
fn a_local_intercept_ends_when_the_victim_jumps_out_of_reach() {
    let mut a = arena(&[(1, (10, 10))]);
    a.sees(50, "JUMPER", (14, 12));
    let mut state = ArmyState::default();
    let tuning = BrainTuning { next_gen: true, ..air_routes() };
    a.strike(&tuning, &mut state);
    assert_eq!(state.strike_target, Some(50));
    a.next_think(|u| {
        u.airborne = true;
        u.cell = (13, 12);
        u.mission = Some(MissionType::Attack);
    });
    a.view.seen[0].cell = (80, 70);
    let commands = a.strike(&tuning, &mut state);
    assert_eq!(state.strike_target, None);
    assert!(commands.iter().all(|c| !matches!(c, Command::Attack { target_id: 50, .. })));
}

fn air_pass_case() -> (Arena, ArmyState) {
    let mut a = arena(&[(1, (12, 12))]);
    a.sees(50, "TANK", (19, 12));
    let mut s = ArmyState::default();
    s.orders.insert(
        1,
        LastOrder {
            kind: STRIKE_ATTACK,
            target: 50,
            frame: a.view.frame,
        },
    );
    air_pass::remember(&a.view, &a.profiles, &mut s, &[&a.view.own[0]]);
    assert_eq!(s.air_passes[&1].target, 50);
    (a, s)
}

#[test]
fn air_pass_waits_for_impact_then_offers_other_targets_to_both_planners() {
    let (mut a, mut s) = air_pass_case();
    a.next_think(|j| {
        j.airborne = true;
        j.ammo_full = false
    });
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    s.orders.clear();
    a.view.frame += 120;
    air_pass::observe(&a.view, &a.profiles, &mut s, |jet, target| {
        (jet, target) == (1, 50)
    });
    assert!(air_pass::pending(&s, &a.view.seen[0]));
    assert!(s.missed_strikes.is_empty());
    a.next_think(|j| {
        j.airborne = false;
        j.ammo_full = true;
    });
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    assert_eq!(s.missed_strikes[&50].hp, 300);
    assert!(s.air_passes.is_empty());
    a.sees(51, "TANK", (30, 12));
    for air_routes in [false, true] {
        let t = BrainTuning {
            next_gen: true,
            air_routes,
            ..BrainTuning::default()
        };
        let mut copy = s.clone();
        a.strike(&t, &mut copy);
        assert_eq!(copy.orders.get(&1).map(|o| o.target), Some(51));
    }
    let until = s.missed_strikes[&50].retry;
    assert_eq!(air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], until, 0), 100);
    a.view.seen[0].hp -= 1;
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    assert!(s.missed_strikes.is_empty());
}

#[test]
fn air_pass_only_counts_a_loaded_return_after_a_real_escape() {
    for (close, shift, damage, expect) in [
        (true, 4, 0, true),
        (false, 4, 0, false),
        (true, 1, 0, false),
        (true, 4, 20, false),
    ] {
        let (mut a, mut s) = air_pass_case();
        a.next_think(|j| {
            j.airborne = true;
            if !close {
                j.cell = (60, 60);
            }
        });
        air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
        a.next_think(|j| j.mission = Some(MissionType::Enter));
        a.view.seen[0].hp -= damage;
        a.view.seen[0].cell.0 += shift;
        air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
        assert_eq!(air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], a.view.frame, 0) < 100, expect);
    }
}

#[test]
fn air_pass_discards_retargeted_or_lost_contacts_and_respects_a_late_hit() {
    for why in 0..3 {
        let (mut a, mut s) = air_pass_case();
        if why == 0 {
            s.orders.get_mut(&1).unwrap().target = 56;
        }
        a.next_think(|j| {
            j.airborne = true;
            j.ammo_full = false;
        });
        air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| true);
        if why == 1 {
            a.view.seen.clear();
        }
        if why == 2 {
            a.view.seen[0].hp -= 100;
        }
        a.view.frame += 180;
        air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
        assert!(s.air_passes.is_empty() && s.missed_strikes.is_empty());
    }
}

#[test]
fn air_pass_remembers_a_late_diversion_before_the_pilot_switches_targets() {
    let (mut a, mut s) = air_pass_case();
    a.next_think(|j| j.airborne = true);
    a.view.seen[0].cell.0 += 4;
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    air_pass::diverted(&a.view, &mut s, 1, 51);
    assert!(s.missed_strikes.is_empty());
    air_pass::diverted(&a.view, &mut s, 1, 50);
    assert!(air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], a.view.frame + 420, 0) < 100);
    a.view.seen[0].cell = (19, 12);
    assert!(air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], a.view.frame + 5000, 0) < 100);
    // A scratch from a different fight does not slow an evasive sentry.
    a.view.seen[0].hp -= 30;
    a.view.frame += 5000;
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    assert!(air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], a.view.frame, 0) < 100);
    a.view.seen[0].cell = (40, 12);
    assert_eq!(air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], a.view.frame + 5000, 0), 100);
    assert!(s.air_passes.is_empty());
}

#[test]
fn air_pass_credits_the_guided_shot_even_if_ammo_updates_later() {
    let (mut a, mut s) = air_pass_case();
    a.next_think(|j| j.airborne = true);
    a.view.seen[0].cell.0 += 5;
    air_pass::observe(&a.view, &a.profiles, &mut s, |jet, id| (jet, id) == (1, 50));
    air_pass::diverted(&a.view, &mut s, 1, 50);
    assert!(s.missed_strikes.is_empty());
    assert!(s.air_passes[&1].released.is_some());
    a.view.frame += 120;
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    assert!(air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], a.view.frame + 1900, 0) < 100);
}

#[test]
fn air_pass_a_brief_loss_of_sight_does_not_reset_a_confirmed_escape() {
    let (mut a, mut s) = air_pass_case();
    a.next_think(|j| j.airborne = true);
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    a.view.seen[0].cell.0 += 4;
    air_pass::diverted(&a.view, &mut s, 1, 50);
    let mut guard = a.view.seen.pop().unwrap();
    a.view.frame += 300;
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    guard.hp -= 33;
    guard.cell = (19, 12);
    a.view.seen.push(guard);
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    assert!(air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], a.view.frame, 0) < 100);
    a.view.seen.clear();
    a.view.frame += 3000;
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    assert!(s.missed_strikes.is_empty());
}

#[test]
fn a_dodged_strike_lowers_expected_gain_but_can_still_be_the_best_use_of_a_jet() {
    let (mut a, mut s) = air_pass_case();
    a.next_think(|j| j.airborne = true);
    a.view.seen[0].cell.0 += 4;
    air_pass::observe(&a.view, &a.profiles, &mut s, |_, _| false);
    air_pass::diverted(&a.view, &mut s, 1, 50);
    s.orders.clear();
    s.air_passes.clear();
    a.view.seen[0].cell = (19, 12);
    a.next_think(|j| j.airborne = false);
    let chance = |splash| air_pass::hit_percent(&a.sim, &s, &a.view.seen[0], a.view.frame, splash);
    assert!(0 < chance(0) && chance(0) < chance(2) && chance(2) < 100);
    for air_routes in [false, true] {
        let tuning = BrainTuning { next_gen: true, air_routes, ..BrainTuning::default() };
        let mut copy = s.clone();
        a.strike(&tuning, &mut copy);
        assert_eq!(copy.orders.get(&1).map(|o| o.target), Some(50));
    }
    a.sees(51, "TANK", (28, 12));
    for air_routes in [false, true] {
        let tuning = BrainTuning { next_gen: true, air_routes, ..BrainTuning::default() };
        let mut copy = s.clone();
        a.strike(&tuning, &mut copy);
        assert_eq!(copy.orders.get(&1).map(|o| o.target), Some(51));
    }
}


#[test]
fn a_fast_lookout_has_more_time_to_evade_a_distant_first_run() {
    let (a, s) = air_pass_case();
    let target = &a.view.seen[0];
    let mut guard = a.profiles.get(target.type_id).unwrap().clone();
    guard.detect_disguise = true;
    guard.speed = 10;
    let mut jet = a.profiles.get(a.view.own[0].type_id).unwrap().clone();
    jet.splash = 0;
    let chance = |from, p| air_pass::estimate(&a.sim, &s, target, a.view.frame, p, &jet, from);
    assert!(chance((60, 12), &guard) < chance((18, 12), &guard));
    let mut parked = guard.clone();
    parked.speed = 0;
    assert_eq!(chance((60, 12), &parked), 100);
}

//! Local combat for a crewed fighting vehicle. The column still picks the
//! objective. Only consider shots in reach or a short, worthwhile finish.
use super::*;

type Cell = (u16, u16);

struct Exposure {
    fire: Vec<(Cell, i32, i64)>,
    protected: i64,
    investment: i64,
    health: i64,
}

impl Exposure {
    fn new(sim: &Simulation, view: &View, profiles: &Profiles, car: &Own, hull: &Profile) -> Self {
        let protected = sim
            .entities()
            .get(car.id)
            .and_then(|e| e.invulnerability())
            .map_or(0, |s| {
                i64::from(s.timer().remaining(sim.session().binary_frame() as i32)).max(0)
            });
        let investment = i64::from(hull.cost.max(1))
            + car
                .cargo
                .iter()
                .filter_map(|&t| profiles.get(t))
                .map(|p| i64::from(p.cost.max(0)))
                .sum::<i64>();
        let mut fire = Vec::new();
        for enemy in view.contacts() {
            if enemy.hp <= 0
                || !view.enemies.contains(&enemy.owner)
                || sim
                    .entities()
                    .get(enemy.id)
                    .is_some_and(|e| e.temporal().is_warped())
            {
                continue;
            }
            let weapons = std::iter::once(Part::Plain(enemy.type_id))
                .chain(enemy.cargo.iter().map(|&t| Part::Rider(enemy.type_id, t)));
            for p in weapons.filter_map(|part| profiles.part(part)) {
                let range = p.ground_range.clamp(0, 32);
                let rate = p.rate_vs(hull).min(i64::from(p.vs_ground[hull.armor]));
                if range > 0
                    && rate > 0
                    && distance_sq(car.cell, enemy.cell) <= (range + BOARD_NEAR).pow(2)
                    && (p.flies
                        || !deck_between(
                            sim,
                            (enemy.cell, enemy.on_bridge),
                            (car.cell, car.on_bridge),
                        ))
                {
                    fire.push((enemy.cell, range * range, rate));
                }
            }
        }
        Self {
            fire,
            protected,
            investment,
            health: i64::from(car.hp.max(1)),
        }
    }

    fn loss(&self, from: Cell, to: Cell, travel: u32, firing: i64) -> i64 {
        let moving = (i64::from(travel) - self.protected).max(0);
        let exposed = (i64::from(travel) + firing - self.protected).max(0) - moving;
        self.fire
            .iter()
            .map(|&(cell, r, rate)| {
                let along = if moving > 0 && distance_to_way_sq(cell, from, to) <= r {
                    moving
                } else {
                    0
                };
                let end = if distance_sq(cell, to) <= r {
                    exposed
                } else {
                    0
                };
                rate.saturating_mul(along + end) / 1000
            })
            .sum()
    }

    fn price(&self, loss: i64) -> i64 {
        loss.saturating_mul(self.investment) / self.health
    }

    // Keep enough health to leave after the shot. A healthy vehicle with
    // cheap riders can afford a hit that a damaged, expensive team cannot.
    fn permits(&self, loss: i64, gain: i64) -> bool {
        loss * 2 < self.health && self.price(loss) < gain
    }
}

pub(super) fn worth_crushing(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    car: &Own,
    enemy: &Seen,
) -> bool {
    let (Some(hull), Some(tank)) = (profiles.get(car.type_id), profiles.get(enemy.type_id)) else {
        return false;
    };
    let risk = Exposure::new(sim, view, profiles, car, hull);
    let travel = approach_frames(car.cell, enemy.cell, &[], hull.speed);
    // The beam already neutralizes this tank. Pay only for freeing the
    // passenger to attack again, not the full value of a second kill.
    risk.permits(
        risk.loss(car.cell, enemy.cell, travel, 15),
        i64::from(tank.cost.max(2)) / 2,
    )
}

pub(in super::super) fn fight(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    car: &Own,
) -> bool {
    if car.passengers == 0
        || car.docked
        || car.airborne
        || car.deployed
        || car.deploy_transitioning
        || orders.held(car.id)
        || state.mode == Mode::Retreat
    {
        return false;
    }
    let Some(hull) = profiles
        .get(car.type_id)
        .filter(|p| carrier(p) && p.speed > 0 && p.ground_range > 0)
    else {
        return false;
    };
    if matches!(
        orders.duty_of(state, car.id),
        Some(
            Duty::Service
                | Duty::Transport
                | Duty::Crew
                | Duty::Evade
                | Duty::Withdraw
                | Duty::PowerAssembly
        )
    ) || state.boarding.values().any(|&(id, _)| id == car.id)
    {
        return false;
    }
    let current = sim
        .entities()
        .attack_target_of(car.id)
        .and_then(|t| t.object_id());
    let risk = Exposure::new(sim, view, profiles, car, hull);
    let here = risk.loss(car.cell, car.cell, 0, 45);
    if here == 0 && current.is_none() && !out_with_attack(state, car.id) {
        return false;
    }
    let range = hull.ground_range.min(32);
    let mut best = None;
    for e in view.contacts() {
        let d = distance_sq(car.cell, e.cell);
        if d > (range + 2).pow(2)
            || !orders.needs_fire(e)
            || !view.enemies.contains(&e.owner)
            || sim
                .entities()
                .get(e.id)
                .is_some_and(|v| v.temporal().is_warped())
        {
            continue;
        }
        let Some(target) = profiles.get(e.type_id).filter(|p| !p.flies) else {
            continue;
        };
        let closing = d > range * range;
        let at = if closing {
            toward(
                car.cell,
                e.cell,
                if d <= (range + 1).pow(2) { 1 } else { 2 },
            )
        } else {
            car.cell
        };
        let shot = |p: &Profile| {
            objective::damage_in_reach(sim, car, p, e, target, distance_sq(at, e.cell))
        };
        let main = shot(hull);
        if main == 0 {
            continue;
        }
        let volley = main
            + car
                .cargo
                .iter()
                .filter_map(|&t| profiles.part(Part::Rider(car.type_id, t)))
                .map(shot)
                .sum::<i64>();
        let hp = orders.remaining_hp(e);
        let lethal = volley >= hp;
        let strategic = target.construction_yard
            || target.is_tech_building
            || target.refinery
            || target.factory.is_some();
        let threat = target.rate_vs(hull) > 0
            && distance_sq(at, e.cell) <= target.ground_range.clamp(0, 32).pow(2);
        if closing
            && (!lethal || !(strategic || threat) || !unit_reaches(sim, profiles, car, at, 0))
        {
            continue;
        }
        let travel = approach_frames(car.cell, at, &[], hull.speed);
        let loss = risk.loss(car.cell, at, travel, 45);
        let value = i64::from(target.cost.max(1));
        let gain = if lethal {
            value
                + if threat {
                    value / 2
                } else if strategic {
                    value / 3
                } else {
                    0
                }
        } else {
            value * volley / hp
        };
        if !risk.permits(loss, gain) {
            continue;
        }
        let score = gain - risk.price(loss) + if current == Some(e.id) { gain / 4 } else { 0 };
        if best.is_none_or(|(old, _, _)| score > old) {
            best = Some((score, e, volley));
        }
    }
    if let Some((_, e, volley)) = best
        && orders.reserve(car.id, Duty::Engage)
    {
        orders.during(Duty::Engage, |o| o.attack(state, &[car], e));
        orders.assign_damage(e, volley);
        orders.hold(car.id);
        return true;
    }
    // Never run from chip damage or trade the current spot for another
    // under essentially the same fire. Prefer the side closer to home.
    if here * 5 < risk.health {
        return false;
    }
    let (x, y) = car.cell;
    let safer = [
        (-4, 0),
        (4, 0),
        (0, -4),
        (0, 4),
        (-3, -3),
        (-3, 3),
        (3, -3),
        (3, 3),
    ]
    .into_iter()
    .filter_map(|(a, b)| Some((x.checked_add_signed(a)?, y.checked_add_signed(b)?)))
    .filter(|&at| at.0 < view.map_size.0 && at.1 < view.map_size.1)
    .filter_map(|at| {
        let loss = risk.loss(at, at, 0, 45);
        (loss * 2 <= here && unit_reaches(sim, profiles, car, at, 0)).then_some((
            loss,
            distance_sq(at, view.base_center),
            at,
        ))
    })
    .min();
    if let Some((_, _, at)) = safer
        && orders.reserve(car.id, Duty::Evade)
    {
        orders.during(Duty::Evade, |o| o.move_to_exact(state, car, at));
        orders.hold(car.id);
        return true;
    }
    false
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn crossing_fire_costs_the_whole_team_and_only_the_unprotected_frames() {
    let mut risk = Exposure {
        fire: vec![((4, 5), 1, 1000)],
        protected: 0,
        investment: 4000,
        health: 600,
    };
    let loss = risk.loss((1, 5), (7, 5), 90, 45);
    assert_eq!(loss, 90);
    assert!(risk.permits(loss, 1200));
    assert!(!risk.permits(loss, 500));
    assert!(!risk.permits(310, 10000));
    assert_eq!(risk.loss((1, 5), (1, 9), 90, 45), 0);
    risk.protected = 60;
    assert_eq!(risk.loss((1, 5), (7, 5), 90, 45), 30);
    risk.protected = 135;
    assert_eq!(risk.loss((1, 5), (4, 5), 90, 45), 0);
    risk.protected = 0;
    risk.health = 150;
    assert!(!risk.permits(loss, 1200));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn finish_a_yard_under_light_fire_but_do_not_lose_a_damaged_crew() {
    use super::super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 96);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let id = sim.spawn_object("BFRT", "Americans", 45, 48, 0, r).unwrap();
    let ps = Profiles::new(sim.interner(), r);
    let key = |n| sim.interner().get(n).unwrap();
    let mut view = huts_view(
        1000,
        vec![Own {
            type_id: key("BFRT"),
            kind: Kind::Vehicle,
            cargo: vec![key("E1"), key("GGI")],
            passengers: 2,
            hp: 600,
            ..engineer_at(id, (45, 48))
        }],
        vec![],
    );
    view.map_size = (96, 96);
    view.owner = key("Americans");
    view.base_center = (20, 48);
    view.enemies.push(key("Russians"));
    let enemy = Seen {
        id: 2001,
        type_id: key("HTNK"),
        kind: Kind::Vehicle,
        owner: key("Russians"),
        hp: 400,
        cell: (49, 48),
        invulnerable: false,
        on_bridge: false,
        cargo: vec![],
    };
    let reach = ps.get(view.own[0].type_id).unwrap().ground_range as u16;
    let yard = Seen {
        id: 2002,
        type_id: key("GACNST"),
        kind: Kind::Building,
        hp: 1,
        cell: (45 + reach + 1, 48),
        ..enemy.clone()
    };
    view.seen = vec![enemy, yard];
    let decide = |view: &View| {
        let mut state = ArmyState {
            mode: Mode::Advance,
            ..Default::default()
        };
        state.wave.push(id);
        let mut orders = Orders::new(view.owner, 1000, 1000);
        assert!(fight(
            &sim,
            view,
            &ps,
            &mut state,
            &mut orders,
            &view.own[0]
        ));
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .next()
            .unwrap()
            .payload
    };
    assert!(matches!(
        decide(&view),
        Command::Attack {
            target_id: 2002,
            ..
        }
    ));
    view.own[0].hp = 15;
    assert!(matches!(decide(&view),Command::Move{target_rx,..} if target_rx < 45));
}

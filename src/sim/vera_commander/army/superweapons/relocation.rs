//! Chronosphere destinations for enemy disposal and isolated siege ships.
use super::*;
pub(super) mod aircraft;

type Square = (u16, u16);
type Removal = ((Square, i64, usize), Square, &'static str);

/// Warp resolves occupants before terrain validation. Only a transported
/// vehicle's actual offset can hit a second target. Do not count organic
/// sources, which can die at the first click.
fn best_impact(
    offsets: &[(i16, i16)],
    targets: &std::collections::BTreeMap<Square, i64>,
    mut legal: impl FnMut(Square) -> bool,
) -> Option<(Square, i64)> {
    let mut scores = std::collections::BTreeMap::new();
    for (&(x, y), &worth) in targets {
        for &(dx, dy) in offsets {
            if let (Some(cx), Some(cy)) = (x.checked_add_signed(-dx), y.checked_add_signed(-dy)) {
                *scores.entry((cx, cy)).or_insert(0i64) += worth;
            }
        }
    }
    scores
        .into_iter()
        .filter(|&(center, _)| legal(center))
        .max_by_key(|&(center, value)| (value, std::cmp::Reverse(center)))
}

// The engine cannot arm another warp for an object in transit.
pub(super) fn in_transit(sim: &Simulation, id: u64) -> bool {
    sim.entities().get_with_status(id).is_some_and(|(unit, status)| {
        unit.chrono_warp_latch() || status.is_warped_out() || unit.is_warping_in()
    })
}

pub(super) fn removal(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    cluster: (Square, i64, usize),
    water: bool,
) -> Option<Removal> {
    let (src, value, count) = cluster;
    let mut offsets = Vec::new();
    let mut targets = std::collections::BTreeMap::new();
    let mut blocked = BTreeSet::new();
    for e in view.contacts() {
        if e.kind.building() {
            continue;
        }
        let Some(p) = profiles.get(e.type_id) else {
            blocked.insert(e.cell);
            continue;
        };
        if e.invulnerable || e.on_bridge || e.hp <= 0 || p.flies || in_transit(sim, e.id) {
            blocked.insert(e.cell);
            continue;
        }
        if grid::inside(e.cell, src) {
            if !p.organic
                && (if water {
                    is_sinkable_enemy_vehicle(p)
                } else {
                    p.kind == Kind::Naval && p.naval
                })
            {
                offsets.push((
                    (i32::from(e.cell.0) - i32::from(src.0)) as i16,
                    (i32::from(e.cell.1) - i32::from(src.1)) as i16,
                ));
            }
        } else if (water && p.naval) || (!water && is_sinkable_enemy_vehicle(p)) {
            // An unarmed vessel can also be crushed by an incoming tank.
            if targets.insert(e.cell, i64::from(p.cost.max(0))).is_some() {
                blocked.insert(e.cell);
            }
        }
    }
    offsets.sort_unstable();
    offsets.dedup();
    let obstacles = LandingObstacles::read(sim, rules, view, memory, false);
    let legal = |center: Square| {
        (src.0.abs_diff(center.0) > 2 || src.1.abs_diff(center.1) > 2)
            && pure_terrain(sim, center, water)
            && !grid::square(center).any(|c| blocked.contains(&c))
            && !view.own.iter().any(|u| grid::inside(u.cell, center))
            && !view.allies.iter().any(|a| grid::inside(a.cell, center))
            && !obstacles
                .buildings
                .iter()
                .any(|&(c, id)| building_overlaps_3x3(sim, rules, c, id, center))
    };
    let (dest, bonus) =
        best_impact(&offsets, &targets, legal).or_else(|| find_square(view, legal).map(|c| (c, 0)))?;
    Some((
        (src, value + bonus, count),
        dest,
        if water { "sinks" } else { "beaches" },
    ))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn disposal_matches_offsets_and_respects_protected_cells() {
    let targets = std::collections::BTreeMap::from([((20, 22), 900), ((22, 21), 1100), ((51, 21), 1700)]);
    let offsets = [(-1, 1), (1, 0)];
    assert_eq!(best_impact(&offsets, &targets, |_| true), Some(((21, 21), 2000)));
    assert_eq!(
        best_impact(&offsets, &targets, |c| c != (21, 21)).unwrap().1,
        1700
    );
    assert_eq!(best_impact(&[], &targets, |_| true), None);
    assert_eq!(best_impact(&offsets, &targets, |_| false), None);
}

/// Move a stranded bombardment ship to a different body of water only
/// when it can open fire there and has no local shore target.
pub(super) fn sea_transfer(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    orders: &Orders<'_>,
    naval: &[&Own],
) -> Option<(u64, Square, Square)> {
    let water = |cell| reach_at(sim, MovementZone::Water, cell);
    let mut best = None;
    'ship: for ship in naval {
        if ship.docked
            || ship.in_team
            || ship.invulnerable
            || ship.on_bridge
            || ship.deployed
            || ship.deploy_transitioning
            || orders.held(ship.id)
            || !matches!(
                ship.mission,
                None | Some(MissionType::Guard | MissionType::AreaGuard)
            )
        {
            continue;
        }
        let Some(gun) = profiles.get(ship.type_id) else {
            continue;
        };
        let src = ship.cell;
        if !gun.naval
            || gun.organic
            || gun.flies
            || !gun.siege_breaker(tuning)
            || gun.ground_range < 2
            || i64::from(ship.hp) * 2 < i64::from(gun.hp)
            || !pure_terrain(sim, src, true)
            || view
                .own
                .iter()
                .any(|u| u.id != ship.id && grid::inside(u.cell, src))
            || view.allies.iter().any(|a| grid::inside(a.cell, src))
            || view.contacts().any(|e| {
                !e.kind.building() && distance_sq(e.cell, src) <= gun.ground_range.clamp(0, 512).pow(2)
            })
        {
            continue;
        }
        let Some(origin) = water(src) else { continue };
        let mut goals = Vec::new();
        for e in view.contacts().filter(|e| e.kind.building() && !e.invulnerable) {
            let Some(p) = profiles.get(e.type_id) else {
                continue;
            };
            if p.is_wall || p.is_insignificant || gun.rate_vs(p) <= 0 {
                continue;
            }
            if strikes::firing_water(src, e.cell, gun.ground_range, |c| water(c) == Some(origin)).is_some() {
                continue 'ship;
            }
            if p.building_worth >= MIN_CLUSTER_VALUE {
                goals.push((p.building_worth, e.cell));
            }
        }
        goals.sort_unstable_by(|a, b| b.cmp(a));
        for (worth, goal) in goals {
            let r = (gun.ground_range - 1).min(24);
            let safe = |c: Square| {
                distance_sq(c, goal) >= (r - 2).max(1).pow(2)
                    && water(c).is_some_and(|sea| sea != origin)
                    && pure_terrain(sim, c, true)
                    && !grid::square(c).any(|at| orders.blocks_ground_cell(at, false))
                    && !view.own.iter().any(|u| grid::inside(u.cell, c))
                    && !view.allies.iter().any(|u| grid::inside(u.cell, c))
                    && !view.contacts().any(|e| {
                        grid::inside(e.cell, c)
                            || profiles.get(e.type_id).is_some_and(|p| {
                                p.rate_vs(gun) > 0
                                    && distance_sq(e.cell, c) <= (p.ground_range.clamp(0, 512) + 2).pow(2)
                            })
                    })
            };
            if let Some(dest) = strikes::firing_water(src, goal, r, safe) {
                best = best.max(Some((worth, ship.id, src, dest)));
                break;
            }
        }
    }
    best.map(|(_, id, src, dest)| (id, src, dest))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn bombardment_can_change_seas_but_not_take_a_bystander() {
    use super::super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Water]\nFloat=100%\n[VehicleTypes]\n0=GUNBOAT\n1=ARMOR\n[BuildingTypes]\n0=FACTORY\n[FACTORY]\nCost=3000\nStrength=1000\n[ARMOR]\nPrimary=Salvo\nCost=2500\nStrength=500\nSpeed=4\n[GUNBOAT]\nNaval=yes\nMovementZone=Water\nSpeedType=Float\nCost=2200\nStrength=600\nSpeed=4\nPrimary=Salvo\n[Salvo]\nDamage=120\nROF=45\nRange=12\nProjectile=Shell\nWarhead=Hit\n[Shell]\nAG=yes\n[Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    flood(
        &mut sim,
        &rules,
        64,
        (0..64).flat_map(|y| (9..=15).chain(38..=48).map(move |x| (x, y))),
    );
    let profiles = Profiles::new(sim.interner(), &rules);
    let ship = Own {
        type_id: sim.interner().get("GUNBOAT").unwrap(),
        hp: 600,
        kind: Kind::Naval,
        category: EntityCategory::Unit,
        ..engineer_at(1, (12, 30))
    };
    let mut v = huts_view(500, vec![ship], Vec::new());
    v.map_size = (64, 64);
    let owner = sim.interner_mut_for_test().intern("Rival");
    v.seen.push(Seen {
        id: 2,
        owner,
        kind: Kind::Building,
        cell: (53, 30),
        type_id: sim.interner().get("FACTORY").unwrap(),
        hp: 1000,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let choose = |v: &View| {
        sea_transfer(
            &sim,
            v,
            &profiles,
            &BrainTuning::default(),
            &Orders::new(v.owner, 1, 500),
            &[&v.own[0]],
        )
    };
    let (_, _, dest) = choose(&v).unwrap();
    assert!((39..48).contains(&dest.0) && distance_sq(dest, (53, 30)) <= 121);
    v.seen[0].cell = (20, 30);
    assert!(choose(&v).is_none());
    v.seen[0].cell = (53, 30);
    v.own.push(engineer_at(3, (12, 31)));
    assert!(choose(&v).is_none());
    v.own.clear();
    v.seen.clear();
    for (id, name, kind, cell) in [
        (4, "ARMOR", Kind::Vehicle, (24, 25)),
        (5, "GUNBOAT", Kind::Naval, (42, 25)),
    ] {
        v.seen.push(Seen {
            id,
            owner,
            kind,
            cell,
            type_id: sim.interner().get(name).unwrap(),
            hp: 500,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
    }
    let aim = |v: &View, water: bool| {
        removal(
            &sim,
            &rules,
            v,
            &Memory::default(),
            &profiles,
            enemy_cluster(v, &profiles, !water, true, |_| true).unwrap(),
            water,
        )
        .unwrap()
        .1
    };
    assert_eq!(aim(&v, true), (42, 25));
    assert_eq!(aim(&v, false), (24, 25));
    v.seen[1].invulnerable = true;
    assert!(!grid::inside(aim(&v, true), (42, 25)));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn warp_collides_before_the_wrong_terrain_kills_the_arrival() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::superweapon::SuperWeaponInstance;
    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\nTrack=0%\n[VehicleTypes]\n0=BOAT\n1=ARMOR\n\
         [BOAT]\nLocomotor={}\nNaval=yes\nSpeedType=Float\nMovementZone=Water\nSpeed=4\nStrength=600\n\
         [ARMOR]\nLocomotor={}\nSpeedType=Track\nMovementZone=Normal\nSpeed=6\nStrength=500\n\
         [SuperWeaponTypes]\n0=A\n1=B\n2=C\n3=Sphere\n4=Warp\n\
         [A]\nType=NoEffect\n[B]\nType=NoEffect\n[C]\nType=NoEffect\n\
         [Sphere]\nType=ChronoSphere\nRechargeTime=1\nPreClick=yes\n\
         [Warp]\nType=ChronoWarp\nRechargeTime=1\nPostClick=yes\nPreDependent=ChronoSphere\n",
        LocomotorKind::Ship.clsid(),
        LocomotorKind::Drive.clsid()
    )))
    .unwrap();
    for (from, to) in [(20, 40), (40, 20)] {
        let mut sim = rival_arena_with_size(&rules, 7, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        flood(
            &mut sim,
            &rules,
            64,
            (0..64).flat_map(|y| (35..=48).map(move |x| (x, y))),
        );
        // The arena's clear cells only define wheel and winged speeds.
        // Post-warp entry checks also need explicit track and float rows.
        let mut terrain = sim.resolved_terrain().unwrap().clone();
        for y in 0..64 {
            for x in (0..35).chain(49..64) {
                let c = terrain.cell_mut_for_test(x, y).unwrap();
                c.speed_costs.track = c.speed_costs.wheel;
                c.speed_costs.float = crate::rules::terrain_rules::SpeedCostProfile::ZERO.float;
                c.base_speed_costs = c.speed_costs;
            }
        }
        sim.install_resolved_terrain_for_new_map(terrain);
        assert!(sim.rebuild_dynamic_navigation(&rules));
        let owner = sim.interner().get("Americans").unwrap();
        let tank = sim.spawn_object("ARMOR", "Russians", 20, 24, 0, &rules).unwrap();
        let boat = sim.spawn_object("BOAT", "Russians", 40, 24, 0, &rules).unwrap();
        let mut orders = Orders::new(owner, 0, 0);
        for (name, x) in [("Sphere", from), ("Warp", to)] {
            let sw = sim.interner().get(name).unwrap();
            let mut inst = SuperWeaponInstance::new(sw, owner, 0);
            inst.set_is_active_for_test(true);
            inst.set_is_ready_for_test(true);
            crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, sw, inst);
            orders.launch_super_weapon(sw, (x, 24));
        }
        sim.apply_house_order_groups(
            orders.into_groups(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            sim.entities()
                .get(if from == 20 { tank } else { boat })
                .is_some_and(crate::sim::commander_bridge::fixtures::in_chrono_warp)
        );
        for _ in 0..240 {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        for id in [tank, boat] {
            assert!(
                !sim.entities().is_alive(id),
                "from {from} survivor {id} (tank {tank}, boat {boat}) at {:?}",
                sim.entities().get(id).map(|u| (u.position.rx(), u.position.ry()))
            );
        }
    }
}

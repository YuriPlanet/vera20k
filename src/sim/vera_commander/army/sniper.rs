//! Infantry and vehicle-mounted snipers shoot from outside visible return fire, then relocate as
//! the enemy closes. Use the passenger weapon, not the empty hull.
use super::*;

fn sniper_weapon(gun: &Profile) -> bool {
    if gun.ground_range < 8 || gun.repairs() || gun.hits_air() || !gun.hits_ground() {
        return false;
    }
    let inf_rate = gun.vs_ground[..3].iter().copied().max().unwrap_or(0);
    let hard_rate = gun.vs_ground[3..9].iter().copied().max().unwrap_or(0);
    i64::from(inf_rate) > 2 * i64::from(hard_rate)
}

pub(in super::super) fn assign(live: Option<(&Simulation, &RuleSet)>, view: &View, profiles: &Profiles, orders: &mut Orders<'_>) {
    for u in view.army().filter(|u| matches!(u.kind, Kind::Infantry | Kind::Vehicle)) {
        if (u.kind == Kind::Infantry
            || profiles.get(u.type_id).is_some_and(|p| p.gunner && !u.cargo.is_empty()))
            && live.and_then(|(sim, rules)| {
                let unit = sim.entities().get(u.id)?;
                let rank = unit.veterancy.rank();
                let obj = sim.interner().object_type(u.type_id, rules)?;
                Some(crate::sim::combat::combat_weapon::personnel_fire_only(
                    obj, rank, unit.current_weapon_number(), rules,
                ))
            }).unwrap_or_else(|| fighting_profile(profiles, u).is_some_and(|p| p.personnel_only || sniper_weapon(p)))
        {
            orders.marksmen.insert(u.id);
        }
    }
    if !orders.marksmen.is_empty() {
        orders.soft_targets.extend(
            view.contacts()
                .filter(|u| profiles.get(u.type_id).is_some_and(|p| p.infantry && !p.flies))
                .map(|u| u.id),
        );
    }
}

pub(super) fn kite(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let mut targeted = BTreeSet::new();
    let mut contacts = None;
    #[cfg(all(test, tests_sim_commander))]
    if orders.marksmen.is_empty() {
        assign(None, view, profiles, orders);
    }
    for u in view.army().filter(|u| !u.docked && !u.deployed) {
        if orders.held(u.id) || !orders.marksmen.contains(&u.id) {
            continue;
        }
        let Some(gun) = fighting_profile(profiles, u) else { continue };
        // Short-range crews can shoot nearby infantry while the column
        // advances. Leave movement, boarding and demolition to their owners.
        if !sniper_weapon(gun) {
            if !state.boarding.contains_key(&u.id)
                && !state.orders.get(&u.id).is_some_and(|o| o.kind == PLANT_C4)
                && let Some(enemy) = view.contacts()
                    .filter(|e| orders.soft_targets.contains(&e.id) && e.hp > 0 && !e.invulnerable
                        && distance_sq(u.cell, e.cell) <= gun.ground_range.min(64).pow(2)
                        && profiles.get(e.type_id).is_some_and(|p| gun.rate_vs(p) > 0)
                        && !deck_between(sim, (u.cell, u.on_bridge), (e.cell, e.on_bridge)))
                    .min_by_key(|e| (distance_sq(u.cell, e.cell), e.id))
            {
                orders.attack(state, &[u], enemy);
                orders.hold(u.id);
            }
            continue;
        }
        let range = gun.ground_range.min(30);
        let (index, reach) = contacts.get_or_insert_with(|| {
            let mut longest = 0;
            let index = super::super::view::ContactGrid::new(view.contacts().inspect(|e| {
                if let Some(p) = profiles.get(e.type_id) {
                    longest = longest.max(p.ground_range);
                }
            }));
            (index, longest.saturating_add(3))
        });
        let separated = |e: &Seen| {
            deck_between(sim, (u.cell, u.on_bridge), (e.cell, e.on_bridge))
        };
        let danger = |cell| {
            index.within(cell, *reach)
                .filter_map(|e| {
                    let their = profiles.get(e.type_id)?;
                    if their.ground_range <= 0 || their.rate_vs(gun) <= 0
                        || (cell == u.cell && separated(e))
                    {
                        return None;
                    }
                    Some((i64::from(their.ground_range) + 3 - i64::from(isqrt(distance_sq(e.cell, cell)))).max(0))
                })
                .sum::<i64>()
        };
        let risk = danger(u.cell);
        let target = index.within(u.cell, range + 5)
            .filter(|e| {
                orders.soft_targets.contains(&e.id)
                    && !e.invulnerable
                    && e.hp > 0
                    && !separated(e)
                    && profiles
                        .get(e.type_id)
                        .is_some_and(|t| !t.flies && gun.rate_vs(t) > 0)
            })
            .min_by_key(|e| {
                (
                    distance_sq(e.cell, u.cell) > range * range,
                    targeted.contains(&e.id),
                    distance_sq(e.cell, u.cell),
                    e.id,
                )
            });
        if risk == 0 {
            let Some(enemy) = target else { continue };
            if distance_sq(enemy.cell, u.cell) <= range * range {
                orders.attack(state, &[u], enemy);
                orders.hold(u.id);
                targeted.insert(enemy.id);
                continue;
            }
        }
        let Some(reach) = reach_of(sim, profiles, u) else {
            continue;
        };
        let score = |cell| {
            (
                danger(cell),
                target.map_or(0, |e| {
                    (isqrt(distance_sq(e.cell, cell)) - (range - 1)).abs()
                }),
                distance_sq(u.cell, cell),
            )
        };
        let best = [
            (-4, 0),
            (-3, -3),
            (0, -4),
            (3, -3),
            (4, 0),
            (3, 3),
            (0, 4),
            (-3, 3),
        ]
        .into_iter()
        .filter_map(|(dx, dy)| {
            reach_cell(
                sim,
                reach,
                (
                    u.cell.0.checked_add_signed(dx)?,
                    u.cell.1.checked_add_signed(dy)?,
                ),
                1,
            )
        })
        .filter(|&cell| !orders.blocks_ground_cell(cell, false))
        .map(|cell| (score(cell), cell))
        .min();
        if let Some((s, cell)) = best
            && (s.0 < risk || (risk == 0 && s < score(u.cell)))
        {
            orders.move_to(state, &[u], cell);
            orders.hold(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn loaded_sniper_backs_off_then_resumes_fire() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::crew_plan::tests::SNIPER_RULES;
    let rules = RuleSet::from_ini(&clear_ground_ini(SNIPER_RULES)).unwrap();
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let id = |name| sim.interner().get(name).unwrap();
    let unit = Own {
        kind: Kind::Vehicle,
        type_id: id("FV"),
        cargo: vec![id("SNIPE")],
        ..engineer_at(1, (25, 25))
    };
    let mut view = huts_view(0, vec![unit], vec![]);
    view.enemies.push(id("Americans"));
    view.add_grouped_contact(Seen {
        id: 2,
        owner: id("Americans"),
        type_id: id("E1"),
        kind: Kind::Infantry,
        cell: (29, 25),
        hp: 125,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let mut checked = Orders::new(view.owner, 1, 0);
    assign(None, &view, &profiles, &mut checked);
    let mut state = ArmyState::default();
    checked.issue_attack(&mut state, &[&view.own[0]], 999);
    assert!(state.orders.is_empty(), "do not inherit the column's hard target");
    checked.issue_attack(&mut state, &[&view.own[0]], 2);
    assert_eq!(state.orders[&1].target, 2);
    let index = super::super::view::ContactGrid::new(view.contacts());
    assert_eq!(index.within((23, 25), 6).count(), 1);
    assert_eq!(index.within((23, 25), 5).count(), 0);
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, 0);
    kite(&sim, &view, &profiles, &mut state, &mut orders);
    assert_eq!(state.orders[&1].kind, MOVE);
    let next = decode_cell_key(state.orders[&1].target);
    assert!(distance_sq(next, (29, 25)) > 36);
    view.own[0].cell = next;
    let mut orders = Orders::new(view.owner, 31, 30);
    kite(&sim, &view, &profiles, &mut state, &mut orders);
    assert_eq!(state.orders[&1].kind, ATTACK);
    assert_eq!(state.orders[&1].target, 2);

    // The nearer infantryman is below the deck. Keep the legal target.
    let mut blocked = view.contact(2).unwrap().clone();
    blocked.id = 3;
    blocked.cell = (next.0 + 1, next.1);
    let mut terrain = sim.resolved_terrain().unwrap().clone();
    let cell = terrain.cell_mut_for_test(blocked.cell.0, blocked.cell.1).unwrap();
    cell.bridge_facts = crate::map::bridge_facts::BridgeCellFacts {
        raw_flags: crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL,
        fixed_deck_level: Some(4),
        ..Default::default()
    };
    sim.install_resolved_terrain_for_new_map(terrain);
    view.own[0].on_bridge = true;
    view.seen.push(blocked);
    let mut orders = Orders::new(view.owner, 61, 60);
    state.orders.clear();
    kite(&sim, &view, &profiles, &mut state, &mut orders);
    assert_eq!(state.orders[&1].target, 2);
    assert_eq!(state.orders[&1].kind, ATTACK);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn custom_named_long_range_gunner_ifv_kites_without_stock_snipe_id() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::crew_plan::tests::SNIPER_RULES;

    let custom_rules = SNIPER_RULES.replace("SNIPE", "MARKSMAN");
    let rules = RuleSet::from_ini(&clear_ground_ini(&custom_rules)).unwrap();
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    assert!(sim.interner().get("SNIPE").is_none());
    let profiles = Profiles::new(sim.interner(), &rules);
    let id = |name| sim.interner().get(name).unwrap();
    let unit = Own {
        kind: Kind::Vehicle,
        type_id: id("FV"),
        cargo: vec![id("MARKSMAN")],
        ..engineer_at(1, (25, 25))
    };
    let mut view = huts_view(0, vec![unit], vec![]);
    view.enemies.push(id("Americans"));
    view.add_grouped_contact(Seen {
        id: 2,
        owner: id("Americans"),
        type_id: id("E1"),
        kind: Kind::Infantry,
        cell: (29, 25),
        hp: 125,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, 0);
    kite(&sim, &view, &profiles, &mut state, &mut orders);
    assert_eq!(state.orders[&1].kind, MOVE);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn anti_armor_long_range_gunner_ifv_is_not_hijacked_by_sniper_kite() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let ini = "\
[InfantryTypes]\n0=E1\n1=GGI\n\
[VehicleTypes]\n0=FV\n\
[Warheads]\n0=RifleWH\n1=GuardWH\n\
[RifleWH]\nVerses=100%,100%,100%,25%,25%,25%,25%,25%,25%,0%,0%\n\
[GuardWH]\nVerses=20%,20%,20%,100%,50%,100%,10%,10%,10%,0%,0%\n\
[Rifle]\nDamage=15\nROF=20\nRange=4\nWarhead=RifleWH\n\
[CRMissile]\nDamage=40\nROF=40\nRange=8\nWarhead=GuardWH\nProjectile=AAProj\n\
[AAProj]\nAA=yes\nAG=yes\n\
[E1]\nStrength=125\nCost=200\nArmor=none\nPrimary=Rifle\n\
[GGI]\nStrength=125\nCost=400\nArmor=flak\nIFVMode=1\nPrimary=Rifle\n\
[FV]\nStrength=200\nCost=600\nSpeed=10\nArmor=light\nGunner=yes\nPassengers=1\nSizeLimit=1\nWeaponCount=2\nWeapon1=Rifle\nWeapon2=CRMissile\n";
    let rules = RuleSet::from_ini(&clear_ground_ini(ini)).unwrap();
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let id = |name| sim.interner().get(name).unwrap();
    let unit = Own {
        kind: Kind::Vehicle,
        type_id: id("FV"),
        cargo: vec![id("GGI")],
        ..engineer_at(1, (25, 25))
    };
    let mut view = huts_view(0, vec![unit], vec![]);
    view.enemies.push(id("Americans"));
    view.add_grouped_contact(Seen {
        id: 2,
        owner: id("Americans"),
        type_id: id("E1"),
        kind: Kind::Infantry,
        cell: (29, 25),
        hp: 125,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, 0);
    kite(&sim, &view, &profiles, &mut state, &mut orders);
    assert!(!orders.held(1), "GGI IFV must remain free for AT/AA combat");
    assert!(!state.orders.contains_key(&1));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn sniper_role_excludes_repairs_and_high_damage_anti_armor_guns() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::crew_plan::tests::SNIPER_RULES;
    let rules = RuleSet::from_ini(&clear_ground_ini(SNIPER_RULES)).unwrap();
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let id = |name| sim.interner().get(name).unwrap();
    let mut gun = profiles.part(Part::Gunner(id("FV"), id("SNIPE"))).unwrap().clone();
    assert!(sniper_weapon(&gun));
    gun.repairs = true;
    assert!(!sniper_weapon(&gun));
    gun.repairs = false;
    gun.vs_ground[0] = i32::MAX;
    gun.vs_ground[3] = i32::MAX;
    assert!(!sniper_weapon(&gun));
    gun.vs_ground[3] = i32::MAX / 2;
    assert!(sniper_weapon(&gun));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn demolition_and_rifle_fire_use_different_targets_on_foot_and_in_a_car() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let p = Profiles::new(sim.interner(), rules);
    let id = |name| sim.interner().get(name).unwrap();
    let foot = Own { type_id: id("GHOST"), kind: Kind::Infantry, ..engineer_at(1, (6, 6)) };
    let car = Own {
        type_id: id("FV"),
        kind: Kind::Vehicle,
        passengers: 1,
        cargo: vec![id("GHOST")],
        ..engineer_at(2, (6, 7))
    };
    let mut crew = vec![foot, car];
    for name in ["SNIPE", "VIRUS"] {
        crew.push(Own { id: crew.len() as u64 + 1, type_id: id(name), ..crew[0].clone() });
        crew.push(Own { id: crew.len() as u64 + 1, cargo: vec![id(name)], ..crew[1].clone() });
    }
    let view = huts_view(90, crew, vec![]);
    let mut o = Orders::new(view.owner, 1, 90);
    let mut s = ArmyState::default();
    assign(None, &view, &p, &mut o);
    assert!(p.get(id("DTRUCK")).unwrap().expendable);
    assert!(p.get(id("DRON")).unwrap().parasite);
    for u in &view.own {
        let gun = fighting_profile(&p, u).unwrap();
        assert!(gun.personnel_only && o.marksmen.contains(&u.id), "crew {}", u.id);
        assert!(gun.rate_vs(p.get(id("E1")).unwrap()) > 0);
        assert_eq!(gun.rate_vs(p.get(id("MTNK")).unwrap()), 0);
        assert_eq!(gun.rate_vs(p.get(id("DEST")).unwrap()), 0);
        assert!(gun.rate_vs(p.get(id("ENGINEER")).unwrap()) > 0);
        o.issue_attack(&mut s, &[u], 99);
        o.push([Command::Attack { attacker_id: u.id, target_id: 99 }]);
    }
    assert!(s.orders.is_empty() && o.groups().is_empty());
    assert!(o.plant_c4(&mut s, &view.own[0], 100));
    assert!(!fighting_profile(&p, &view.own[1]).unwrap().c4);
    let other = Own { cargo: vec![id("GGI")], ..view.own[1].clone() };
    assert!(!fighting_profile(&p, &other).unwrap().personnel_only);
}

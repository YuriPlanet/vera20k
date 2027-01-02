//! Share a volley across ordinary direct-fire orders before they are issued.
//! Never turn an opportunity to shoot into a new movement or pursuit order.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Budget {
    damage: BTreeMap<u64, i64>,
    fired: BTreeSet<u64>,
    contacts: BTreeSet<(u64, u64)>,
}

impl Budget {
    pub(super) fn left(&self, e: &Seen) -> i64 {
        i64::from(e.hp).saturating_sub(self.damage.get(&e.id).copied().unwrap_or(0))
    }

    pub(super) fn reserve(&mut self, id: u64, target: u64, damage: i64) {
        if damage > 0 && self.fired.insert(id) {
            self.add(target, damage);
        }
    }

    fn add(&mut self, id: u64, damage: i64) {
        let total = self.damage.entry(id).or_default();
        *total = total.saturating_add(damage.max(0));
    }

    // Rebuild on every survey. Don't charge missed shells to an enemy
    // that has moved off the aim point or count shots at the ground.
    pub(super) fn launched(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        view: &View,
        profiles: &Profiles,
    ) {
        use crate::sim::projectile::ProjectileTarget;
        for (&id, round) in sim.projectiles().iter() {
            let ProjectileTarget::Entity(target) = round.target() else {
                continue;
            };
            if sim.projectiles().is_detonating(id)
                || !sim.in_logic_vector(id)
                || round.payload().area_damage() <= 0
            {
                continue;
            }
            if view.unit(round.source_id()).is_some() || view.unit(target).is_some() {
                self.contacts.insert((round.source_id(), target));
            }
            if round
                .firer_house()
                .or(round.payload().source_house())
                .or_else(|| sim.entities().get(round.source_id()).map(|e| e.owner()))
                != Some(view.owner)
            {
                continue;
            }
            let Some(e) = view.contact(target) else {
                continue;
            };
            let aim = round.last_target_position();
            if !round.tracks_target()
                && (aim.x.div_euclid(256) != i32::from(e.cell.0)
                    || aim.y.div_euclid(256) != i32::from(e.cell.1))
            {
                continue;
            }
            let Some(w) = round
                .payload()
                .installed_weapon()
                .and_then(|key| rules.weapon(sim.interner().resolve(key)))
            else {
                continue;
            };
            let Some(p) = profiles.get(e.type_id) else {
                continue;
            };
            if let Some(verses) = rules
                .weapon_warhead(w)
                .and_then(|wh| wh.verses_f64.get(p.armor))
            {
                self.add(
                    e.id,
                    (f64::from(round.payload().area_damage()) * verses) as i64,
                );
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Exchange<'a> {
    pub sim: &'a Simulation,
    pub rules: &'a RuleSet,
    pub view: &'a View,
    pub profiles: &'a Profiles,
}

// An ordinary new order replaces this entry. Until then, do not start
// the same losing pursuit again just because the target kept moving.
pub(super) const BREAK_CONTACT: u8 = 65;
pub(super) enum Choice {
    Disengage,
    Fire(u64, i64),
    Hold,
}

impl Exchange<'_> {
    // A pursuit begins when a moving opponent is leaving our reach,
    // not when a formation is still approaching a planned objective.
    fn leaving(
        &self,
        u: &Own,
        e: &Seen,
        r: i32,
        last: Option<&LastOrder>,
        budget: &Budget,
    ) -> bool {
        use crate::sim::components::NavTargetRef;
        let d = distance_sq(u.cell, e.cell);
        if d <= r * r {
            return false;
        }
        if last.is_some_and(|o| o.target == e.id && o.kind == BREAK_CONTACT) {
            return true;
        }
        let locked =
            self.locked(u, e) || last.is_some_and(|o| o.kind == ATTACK && o.target == e.id);
        // An attack order also exists while approaching from far away.
        // Outside the edge, require evidence of fire between this pair.
        // A reload timer might refer to a shot at a different opponent.
        let traded = locked
            && (budget.contacts.contains(&(u.id, e.id)) || budget.contacts.contains(&(e.id, u.id)));
        (traded || d <= (r + 2).pow(2))
            && self
                .sim
                .entities()
                .get(e.id)
                .and_then(|o| o.navigation.nav_com())
                .is_some_and(
                    |to| matches!(to, NavTargetRef::Cell{rx,ry} if distance_sq(u.cell,(rx,ry))>d),
                )
    }

    pub(super) fn locked(&self, u: &Own, e: &Seen) -> bool {
        self.sim
            .entities()
            .attack_target_of(u.id)
            .and_then(|t| t.object_id())
            == Some(e.id)
    }
    fn advantage(&self, u: &Own, p: &Profile, e: &Seen, foe: &Profile) -> bool {
        // Require nearby survivors that can fight this opponent. Count
        // supporting fire on the route even when the fleeing target is weak.
        let power = |a: &Profile, hp: i32, victim: &Profile| {
            i128::from(a.rate_vs(victim).max(0)) * i128::from(hp.max(0))
        };
        let friends: i128 = self
            .view
            .army()
            .filter(|a| !a.docked && distance_sq(u.cell, a.cell) <= 36)
            .filter_map(|a| Some(power(self.profiles.get(a.type_id)?, a.hp, foe)))
            .sum();
        let foes: i128 = self
            .view
            .contacts()
            .filter_map(|b| {
                let q = self.profiles.get(b.type_id)?;
                let reach = q.range.clamp(6, 32);
                (distance_sq(e.cell, b.cell) <= reach * reach).then(|| power(q, b.hp, p))
            })
            .sum();
        friends * 4 > foes * 5
    }

    pub(super) fn select(
        &self,
        budget: &Budget,
        u: &Own,
        goal: &Seen,
        last: Option<&LastOrder>,
    ) -> Option<Choice> {
        let p = self.profiles.get(u.type_id)?;
        let enemy = self.profiles.get(goal.type_id)?;
        if !u.kind.fights()
            || !goal.kind.fights()
            || u.docked
            || u.in_team
            || u.hp <= 0
            || u.deploy_transitioning
            || u.disguised_as_enemy
            || p.airport_bound
            || p.parasite
            || p.c4
            || p.teleport_move
            || p.repairs()
            || p.open_topped
            || p.gunner && u.passengers > 0
            || p.range < 2
            || budget.fired.contains(&u.id)
            || !self
                .view
                .contact(goal.id)
                .is_some_and(|e| e.hp > 0 && !e.invulnerable)
        {
            return None;
        }
        let range = if enemy.flies {
            p.air_range
        } else {
            p.ground_range
        }
        .clamp(1, 64);
        let leaving = self.leaving(u, goal, range, last, budget);
        if !leaving && distance_sq(u.cell, goal.cell) > (range + 1).pow(2) {
            return None;
        }
        // Don't take over special attacks, launchers, or a tactical move
        // toward a target that cannot yet be fired on.
        if direct_damage(self.sim, self.rules, u, goal, enemy.armor, !leaving).is_none()
            || !leaving && !tactics::can_fire_now(self.sim, self.rules, u.id, goal.id)
        {
            return None;
        }
        let current = self
            .sim
            .entities()
            .attack_target_of(u.id)
            .and_then(|t| t.object_id());
        let best = self
            .view
            .contacts()
            .filter_map(|e| {
                let left = budget.left(e);
                if left <= 0
                    || e.invulnerable
                    || !e.kind.fights()
                    || distance_sq(u.cell, e.cell) > (range + 1).pow(2)
                    || distance_sq(e.cell, goal.cell) > 10 * 10
                {
                    return None;
                }
                let other = self.profiles.get(e.type_id)?;
                if other.flies != enemy.flies
                    || other.naval != enemy.naval
                    || other.airport_bound != enemy.airport_bound
                    || other.underwater != enemy.underwater
                    || p.rate_vs(other) <= 0
                {
                    return None;
                }
                let damage = volley(self.sim, self.rules, u, e, other.armor)?;
                if !tactics::can_fire_now(self.sim, self.rules, u.id, e.id) {
                    return None;
                }
                let attacking = other.rate_vs(p) > 0 || e.id == goal.id;
                let key = (
                    left > damage,
                    !attacking,
                    (left - 1) / damage,
                    left == i64::from(e.hp),
                    left * 10 / damage,
                    current != Some(e.id),
                    e.id != goal.id,
                    distance_sq(u.cell, e.cell),
                    e.id,
                );
                Some((key, e.id, damage))
            })
            .min_by_key(|x| x.0);
        if let Some((_, id, damage)) = best {
            return Some(Choice::Fire(id, damage));
        }
        if leaving && !self.advantage(u, p, goal, enemy) {
            return Some(Choice::Disengage);
        }
        if budget.left(goal) <= 0 {
            return Some(Choice::Hold);
        }
        None
    }
}

pub(super) fn volley(
    sim: &Simulation,
    rules: &RuleSet,
    gun: &Own,
    target: &Seen,
    armor: usize,
) -> Option<i64> {
    direct_damage(sim, rules, gun, target, armor, true)
}

fn direct_damage(
    sim: &Simulation,
    rules: &RuleSet,
    gun: &Own,
    target: &Seen,
    armor: usize,
    check_range: bool,
) -> Option<i64> {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let ent = sim.entities().get(gun.id)?;
    let ty = sim.interner().object_type(gun.type_id, rules)?;
    let mission = sim.entities().mission(gun.id)?;
    let facts = combat_weapon::attacker_facts(ent, mission, ty);
    let (_, choice) = combat_weapon::select_weapon_against_in_query(
        rules,
        ent,
        ty,
        &facts,
        Some(&TargetKind::Entity(target.id)),
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        sim.resolved_terrain()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
        Some(sim.house_alliances()),
    )?;
    let w = choice?.weapon;
    let d = i64::from(distance_sq(gun.cell, target.cell)) * 256 * 256;
    if rules.weapon_projectile(w).is_some_and(|p| p.vertical)
        || w.spawner
        || w.suicide
        || w.never_use
        || w.damage <= 0
        || w.range_leptons <= 0
        || check_range && d > i64::from(w.range_leptons).pow(2)
        || d < i64::from(w.minimum_range_leptons.max(0)).pow(2)
    {
        return None;
    }
    let wh = rules.weapon_warhead(w)?;
    if wh.temporal || wh.mind_control || wh.parasite || wh.is_locomotor || wh.ivan_bomb {
        return None;
    }
    let verses = *wh.verses_f64.get(armor)?;
    let shot = (f64::from(w.damage) * verses) as i64;
    (shot > 0).then(|| shot.saturating_mul(i64::from(w.burst.max(1))))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn local_volleys_split_ground_air_and_surface_fire_before_orders() {
    use crate::sim::projectile::{ProjectileCoord, ProjectilePayload, ProjectileTarget};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    for (name, other, water, air) in [
        ("MTNK", "MTNK", false, false),
        ("JUMPJET", "MTNK", false, true),
        ("DISK", "MTNK", false, true),
        ("DEST", "DEST", true, false),
    ] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 64);
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        if water {
            crate::sim::arena_fixture::flood(
                &mut sim,
                r,
                64,
                (22..50).flat_map(|x| (22..50).map(move |y| (x, y))),
            );
        }
        let ids: Vec<_> = (33..36)
            .map(|y| sim.spawn_object(name, "Russians", 32, y, 0, r).unwrap())
            .collect();
        if air {
            for &id in &ids {
                sim.entities_mut_for_test()
                    .get_mut(id)
                    .unwrap()
                    .position
                    .put_z(700);
            }
        }
        let victim = sim.spawn_object(other, "Americans", 35, 34, 0, r).unwrap();
        let fresh = sim.spawn_object(other, "Americans", 35, 35, 0, r).unwrap();
        let far = sim.spawn_object(other, "Americans", 45, 35, 0, r).unwrap();
        for id in [victim, far] {
            sim.entities_mut_for_test()
                .health_mut(id)
                .unwrap()
                .set_for_test(1);
        }
        let owner = sim.entities().get(ids[0]).unwrap().owner();
        let decide = |sim: &Simulation| {
            let p = Profiles::new(sim.interner(), r);
            let v = View::read(sim, r, &p, owner, true, true).unwrap();
            let mut state = ArmyState::default();
            let mut orders = Orders::new(owner, 0, 0);
            orders.coordinate_fire(sim, r, &v, &p);
            let units = ids
                .iter()
                .map(|&id| v.unit(id).unwrap())
                .collect::<Vec<_>>();
            orders.attack(&mut state, &units, v.contact(fresh).unwrap());
            orders
                .into_groups()
                .into_iter()
                .flatten()
                .filter_map(|o| match o.payload {
                    Command::Attack { target_id, .. } => Some(target_id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(decide(&sim), vec![victim, fresh, fresh], "{name}");
        // A shell aimed at the victim's current cell already covers it.
        let w = r.weapon("105mm").unwrap();
        let wh = sim
            .interner_mut_for_test()
            .intern(&r.weapon_warhead(w).unwrap().id);
        let gun = sim.interner_mut_for_test().intern("105mm");
        let shell = ProjectilePayload::new(w.damage, wh, None, false)
            .with_source_house(Some(owner))
            .with_installed_weapon(Some(gun));
        sim.projectiles_mut_for_test().construct(
            900,
            900,
            0,
            ids[0],
            ProjectileTarget::Entity(victim),
            shell,
        );
        sim.projectiles_mut_for_test().retarget(
            900,
            ProjectileTarget::Entity(victim),
            ProjectileCoord::new(35 * 256 + 128, 34 * 256 + 128, 0),
        );
        sim.set_logic_order_for_test(vec![ids[0], ids[1], ids[2], victim, fresh, far, 900]);
        assert_eq!(
            decide(&sim),
            vec![fresh, fresh, fresh],
            "already covered {name}"
        );
        let p = Profiles::new(sim.interner(), r);
        let v = View::read(&sim, r, &p, owner, true, true).unwrap();
        let mut budget = Budget::default();
        budget.launched(&sim, r, &v, &p);
        assert!(budget.contacts.contains(&(ids[0], victim)));
        assert!(!budget.contacts.contains(&(ids[0], fresh)));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_retreating_peer_cannot_pull_a_lone_tank_out_of_line() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    for reinforced in [false, true] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 64);
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let gun = sim.spawn_object("MTNK", "Russians", 32, 32, 0, r).unwrap();
        if reinforced {
            sim.spawn_object("MTNK", "Russians", 32, 33, 0, r).unwrap();
        }
        let owner = sim.entities().get(gun).unwrap().owner();
        let profiles = Profiles::new(sim.interner(), r);
        let range = profiles
            .get(sim.interner().get("MTNK").unwrap())
            .unwrap()
            .ground_range;
        let victim = sim
            .spawn_object("MTNK", "Americans", 33 + range as u16, 32, 0, r)
            .unwrap();
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(gun)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(victim)));
        sim.entities_mut_for_test()
            .get_mut(victim)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::Cell {
                rx: 47,
                ry: 32,
            }));
        let v = View::read(&sim, r, &profiles, owner, true, true).unwrap();
        let mut state = ArmyState::default();
        let mut orders = Orders::new(owner, 0, 0);
        orders.coordinate_fire(&sim, r, &v, &profiles);
        let mut unit = v.unit(gun).unwrap().clone();
        unit.mission = Some(MissionType::Attack);
        // A distant objective moving away has never exchanged fire.
        // A live attack order alone is not evidence of a pursuit.
        let mut distant = v.contact(victim).unwrap().clone();
        distant.cell.0 = 45;
        let exchange = Exchange {
            sim: &sim,
            rules: r,
            view: &v,
            profiles: &profiles,
        };
        let last = LastOrder {
            kind: ATTACK,
            target: victim,
            frame: 0,
        };
        let mut budget = Budget::default();
        budget.contacts.insert((gun, 9999));
        assert!(!exchange.leaving(&unit, &distant, range, Some(&last), &budget));
        budget.contacts.insert((gun, victim));
        assert!(exchange.leaving(&unit, &distant, range, Some(&last), &budget));
        orders.attack(&mut state, &[&unit], v.contact(victim).unwrap());
        let cmd = &orders.groups()[0][0].payload;
        assert_eq!(matches!(cmd, Command::Attack { .. }), reinforced, "{cmd:?}");
        assert_eq!(matches!(cmd, Command::Stop { .. }), !reinforced, "{cmd:?}");
        if !reinforced {
            drop(orders);
            sim.entities_mut_for_test()
                .attack_target_mut_for_test(gun)
                .unwrap()
                .set_for_test(None);
            let mut next = View::read(&sim, r, &profiles, owner, true, true).unwrap();
            next.seen
                .iter_mut()
                .find(|e| e.id == victim)
                .unwrap()
                .cell
                .0 += 5;
            let mut orders = Orders::new(owner, 30, 30);
            orders.coordinate_fire(&sim, r, &next, &profiles);
            orders.attack(&mut state, &[&unit], next.contact(victim).unwrap());
            assert!(orders.held(gun) && orders.groups().is_empty());
            drop(orders);
            sim.spawn_object("MTNK", "Russians", 32, 33, 0, r).unwrap();
            let mut joined = View::read(&sim, r, &profiles, owner, true, true).unwrap();
            joined
                .seen
                .iter_mut()
                .find(|e| e.id == victim)
                .unwrap()
                .cell
                .0 += 5;
            let mut orders = Orders::new(owner, 60, 60);
            orders.coordinate_fire(&sim, r, &joined, &profiles);
            orders.attack(&mut state, &[&unit], joined.contact(victim).unwrap());
            assert!(matches!(
                orders.groups()[0][0].payload,
                Command::Attack { .. }
            ));
        }
    }
}

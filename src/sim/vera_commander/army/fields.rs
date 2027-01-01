//! Mobile radiation screens. Use a reachable bank, never the hostile ship's cell.
use super::*;

type Tile = (u16, u16);

fn crosses(from: Tile, to: Tile, at: Tile, r: i32) -> bool {
    // Shortest distance to the planned haul, without sampling the path.
    let (x, y) = (
        i64::from(to.0) - i64::from(from.0),
        i64::from(to.1) - i64::from(from.1),
    );
    let (a, b) = (
        i64::from(at.0) - i64::from(from.0),
        i64::from(at.1) - i64::from(from.1),
    );
    let along = a * x + b * y;
    let len = x * x + y * y;
    if along <= 0 {
        return distance_sq(from, at) <= r * r;
    }
    if along >= len {
        return distance_sq(to, at) <= r * r;
    }
    i128::from(a * y - b * x).pow(2) <= i128::from(r * r) * i128::from(len)
}

fn target(e: &Seen) -> bool {
    !e.invulnerable && matches!(e.kind, Kind::Infantry | Kind::Vehicle | Kind::Naval)
}

// A promotion or a weapon module can replace the deployed weapon.
// Use the same slot and resolver as the engine, including the site's
// damage warhead rather than the one which creates the field.
pub(super) fn site<'a>(
    sim: &'a Simulation,
    rules: &'a RuleSet,
    ps: &'a Profiles,
    ty: InternedId,
    unit: Option<u64>,
) -> Option<(i32, impl Fn(InternedId) -> i32 + 'a)> {
    use super::super::model::{FIELD_SLOT, field_radius};
    let object = sim.interner().object_type(ty, rules)?;
    let gun = match unit {
        Some(id) => {
            crate::sim::combat::combat_weapon::resolve_weapon_index(
                rules,
                sim.entities().get(id)?,
                object,
                FIELD_SLOT as i32,
                sim.entities(),
                sim.interner(),
            )?
            .weapon
        }
        None => rules.weapon(object.weapon_at(FIELD_SLOT)?)?,
    };
    let radius = field_radius(object, rules, gun);
    if !(1..=255).contains(&radius) {
        return None;
    }
    let rad = crate::rules::phobos_radiation::effective_radiation(rules, gun.rad_type.as_deref());
    let wh = rules.warhead(rad.site_warhead)?;
    let building_delay = if rules.radiation.use_global_rad_application_delay {
        rules.radiation.application_delay_building
    } else {
        rad.application_delay_building
    };
    let buildings = rules.phobos() && building_delay > 0;
    Some((radius, move |id| {
        let Some(p) = ps.get(id) else { return 0 };
        if (!buildings && p.kind.building()) || !sim.interner().object_type(id, rules)
            .is_some_and(|t| !t.immune_to_radiation && !t.immune) { return 0; }
        let verses = wh.verses_f64.get(p.armor).copied().unwrap_or(0.0);
        (f64::from(gun.rad_level.min(rad.level_max)) * rad.level_factor * verses).ceil() as i32
    }))
}

pub(in super::super) fn needed(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    ps: &Profiles,
    ty: InternedId,
) -> bool {
    let Some((radius, hurts)) = site(sim, rules, ps, ty, None) else {
        return false;
    };
    let mut troops = 0;
    let mut ships = 0;
    for e in view.contacts().filter(|e| target(e) && hurts(e.type_id) > 0) {
        if e.kind == Kind::Naval {
            if view
                .own
                .iter()
                .any(|b| b.kind.building() && distance_sq(b.cell, e.cell) <= (radius + 14).pow(2))
            {
                ships += 1;
            }
        } else {
            troops += 1;
        }
    }
    let wanted = ((troops / 6).min(2) + (ships + 1) / 2).min(3);
    view.own
        .iter()
        .map(|u| u.type_id)
        .chain(super::super::supply::pending(sim, view))
        .filter(|&id| ps.get(id).is_some_and(|p| p.field_radius > 0))
        .count()
        < wanted
}

// Estimate two pulses, discount distant cells and cap the gain at
// remaining health. A destroyed unit costs more than a recoverable hit.
// Only price the part of a friendly route that can enter a live field
// before it can be cancelled. A distant destination is not present traffic.
fn transit_risk(from:Tile, goal:Tile, center:Tile, radius:i32, peak:i32,hp:i32,speed:i32)->i64 {
    let per_frame=vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed);
    let steps=((per_frame*120+255)/256).min(isqrt(distance_sq(from,goal)));
    (1..=steps).map(|n|exposure(center,radius,toward(from,goal,n),peak,hp))
        .max().unwrap_or(0)
}

#[test]
fn price_an_imminent_crossing_but_not_a_distant_route() {
    assert_eq!(transit_risk((1,20),(40,20),(30,20),6,100,100,4),0);
    assert!(transit_risk((22,20),(40,20),(30,20),6,100,100,6)>0);
    assert_eq!(transit_risk((22,20),(40,20),(30,20),6,0,100,6),0);
}

fn exposure(center: Tile, radius: i32, cell: Tile, peak: i32, hp: i32) -> i64 {
    let d = distance_sq(center, cell);
    if hp <= 0 || peak <= 0 || d > radius * radius { return 0; }
    let depth = (radius - isqrt(d)).max(1);
    let harm = i64::from(peak) * 2 * i64::from(depth) / i64::from(radius.max(1));
    let hp = i64::from(hp);
    harm.min(hp) + if harm >= hp { hp } else { 0 }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn field_exposure_distinguishes_an_edge_graze_from_a_kill() {
    assert_eq!(exposure((10,10),10,(11,10),100,100),200);
    assert_eq!(exposure((10,10),10,(19,10),100,500),20);
    assert_eq!(exposure((10,10),10,(21,10),100,50),0);
    assert_eq!(exposure((10,10),10,(11,10),0,100),0);
}

pub(super) fn guard(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    ps: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    resting: &mut BTreeSet<u64>,
) {
    let mut avoid = None;
    let mut covered = Vec::new();
    for u in view
        .army()
        .filter(|u| u.kind == Kind::Infantry && !u.in_team && !u.docked)
    {
        // A promotion can add a field to a previously unarmed deployment.
        // Check the current weapon even if the base profile has no field.
        if !sim
            .interner()
            .object_type(u.type_id, rules)
            .is_some_and(|ty| ty.deployer && ty.immune_to_radiation)
        {
            continue;
        }
        if resting.contains(&u.id)
            || orders.held(u.id)
            || state.boarding.contains_key(&u.id)
            || state.trips.iter().any(|t| t.passengers.contains(&u.id))
            || state.drops.iter().any(|t| t.passengers.contains(&u.id))
        {
            continue;
        }
        let Some((radius, hurts)) = site(sim, rules, ps, u.type_id, Some(u.id)) else {
            continue;
        };
        let last = state.orders.get(&u.id);
        if u.deploy_transitioning
            || last.is_some_and(|o| {
                o.kind == evacuation::EVACUATE && view.frame.saturating_sub(o.frame) < 90
            })
        {
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        let enemies: Vec<_> = view
            .contacts()
            .filter(|e| {
                target(e) && distance_sq(e.cell, u.cell) <= (radius + 18).pow(2) && hurts(e.type_id) > 0
            })
            .map(|e| (e.cell, e.kind == Kind::Naval))
            .collect();
        if enemies.is_empty() && !u.deployed {
            continue;
        }
        let mut friendly = Vec::new();
        let mut exposed_building = false;
        for (cell, id) in view
            .own
            .iter()
            .filter(|a| !a.airborne && a.id != u.id)
            .map(|a| (a.cell, a.type_id))
            .chain(view.allies.iter().map(|a| (a.cell, a.type_id)))
            .filter(|&(_, id)| hurts(id) > 0)
        {
            if ps.get(id).is_some_and(|t| t.kind.building())
                && let Some(ty) = sim.interner().object_type(id, rules)
            {
                for (dx, dy) in ty.foundation.cell_offsets() {
                    if let (Some(x), Some(y)) =
                        (cell.0.checked_add_signed(dx), cell.1.checked_add_signed(dy))
                    {
                        // Even a small part of a foundation can receive a dose.
                        exposed_building |= distance_sq(u.cell, (x, y)) <= (radius + 1).pow(2);
                        friendly.push((x, y));
                    }
                }
            } else if distance_sq(cell, u.cell) <= (radius + 18).pow(2) {
                friendly.push(cell);
            }
        }
        // Leave a margin for traffic on the way in. Once deployed, a
        // ship briefly diving or drifting over the edge need not move us.
        // Actual falloff reaches an extra half cell past CellSpread.
        let clearance = if u.deployed { radius + 1 } else { radius + 2 };
        let traffic: Vec<_> = view
            .own
            .iter()
            .filter(|a| !a.airborne && !a.kind.building() && a.id != u.id && hurts(a.type_id) > 0)
            .filter_map(|a| {
                let crate::sim::components::NavTargetRef::Cell { rx, ry } =
                    sim.entities().get(a.id)?.navigation.nav_com()?
                else {
                    return None;
                };
                Some((a.cell, (rx, ry)))
            })
            .collect();
        let safe = |at| {
            if traffic
                .iter()
                .any(|&(from, to)| crosses(from, to, at, clearance))
            {
                return false;
            }
            friendly
                .iter()
                .all(|&c| distance_sq(at, c) > clearance * clearance)
        };
        let effective = if u.deployed {
            radius
        } else {
            (radius - 1).max(1)
        };
        let recent =
            last.is_some_and(|o| o.kind == DEPLOY && view.frame.saturating_sub(o.frame) < 120);
        let hit = |at| {
            enemies
                .iter()
                .any(|&(c, _)| distance_sq(at, c) <= effective * effective)
        };
        if !u.deployed && recent {
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        // A blanket exclusion around every passing tank used to lose
        // entire infantry waves at the edge of a defended base. Only
        // trade incidental damage to our own combatants for a clear win.
        // Never move towards a speculative trade or irradiate allies.
        let swarmed = || {
            let mut count = 0;
            let mut gain = 0;
            for e in view.contacts().filter(|e| target(e) && e.kind == Kind::Infantry) {
                let hit = exposure(u.cell, radius, e.cell, hurts(e.type_id), e.hp);
                if hit > 0 { count += 1; gain += hit; }
            }
            if count < 4 || gain == 0 || view.allies.iter().any(|a|
                distance_sq(a.cell,u.cell) <= (radius+1).pow(2) && hurts(a.type_id)>0)
            { return false; }
            let mut loss = 0;
            for a in view.own.iter().filter(|a| a.id != u.id && !a.airborne && a.hp > 0) {
                if a.invulnerable { continue; }
                let peak = hurts(a.type_id);
                if peak <= 0 { continue; }
                let inside = distance_sq(a.cell, u.cell) <= (radius+1).pow(2);
                let moving=sim.entities().get(a.id).and_then(|e|e.navigation.nav_com())
                    .map_or(0,|goal|match goal {
                        crate::sim::components::NavTargetRef::Cell{rx,ry} =>
                            transit_risk(a.cell,(rx,ry),u.cell,radius,peak,a.hp,
                                ps.get(a.type_id).map_or(0,|p|p.speed)),
                        _=>0,
                    });
                if !inside && moving==0 {continue;}
                if a.kind.building() || a.passengers > 0 {
                    return false;
                }
                // An exposed specialist counts more than ordinary infantry.
                // Count its actual risk instead of vetoing a whole defense
                // for one passer-by. Protect economic assets and passengers.
                let weight = match a.kind {
                    Kind::Vehicle | Kind::Infantry | Kind::Naval => 1,
                    Kind::Harvester => return false,
                    _ => 3,
                };
                let here = exposure(u.cell, radius, a.cell, peak, a.hp);
                loss += weight * here.max(moving);
            }
            gain > if count >= 8 { 2 * loss } else { 3 * loss }
        };
        let clear = safe(u.cell) || (!exposed_building && hit(u.cell) && swarmed());
        if u.deployed || (clear && hit(u.cell)) {
            if u.deployed && (!clear || (!hit(u.cell) && !recent)) {
                orders.deploy(state, u);
            } else {
                if !u.deployed {
                    orders.deploy(state, u);
                }
                covered.push(u.cell);
            }
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        // Advance only as far as needed to put the approach inside the field.
        let Some(zone) = reach_of(sim, ps, u) else {
            continue;
        };
        let blocks = avoid.get_or_insert_with(|| StructureAvoidance::new(sim, rules, view, ps));
        let mut best = None;
        for dy in -14i16..=14 {
            for dx in -14i16..=14 {
                let (Some(x), Some(y)) = (
                    u.cell.0.checked_add_signed(dx),
                    u.cell.1.checked_add_signed(dy),
                ) else {
                    continue;
                };
                let at = (x, y);
                let cost = distance_sq(at, u.cell);
                if cost > 14 * 14
                    || !hit(at)
                    || !safe(at)
                    || covered
                        .iter()
                        .any(|&c| distance_sq(at, c) < effective * effective)
                    || !reaches(sim, zone, at, 0)
                    || blocks.cell_blocks_ground_move(at, true)
                {
                    continue;
                }
                let score = enemies
                    .iter()
                    .filter(|&&(c, _)| distance_sq(at, c) <= effective * effective)
                    .map(|&(_, ship)| if ship { 3 } else { 1 })
                    .sum::<i32>()
                    .min(8);
                let key = (cost - 12 * score, at);
                if best.is_none_or(|old| key < old) {
                    best = Some(key);
                }
            }
        }
        if let Some((_, at)) = best {
            orders.move_to_exact(state, u, at);
            covered.push(at);
            resting.insert(u.id);
            orders.hold(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::tests::{engineer_at, huts_view};
    use super::*;

    #[test]
    fn protect_a_mining_route_even_when_both_ends_are_clear() {
        assert!(crosses((1, 1), (30, 1), (15, 3), 4));
        assert!(!crosses((1, 1), (30, 1), (15, 6), 4));
        assert!(!crosses((1, 1), (3, 1), (15, 1), 4));
    }

    #[test]
    fn a_deployment_needs_a_live_field_weapon_even_after_a_rename() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut unit = rules.object("DESO").unwrap().clone();
        unit.id = "BANK_GUARD".into();
        assert!(Profile::of(&unit, rules).field_radius > 1);
        unit.weapon_list[1] = unit.weapon_list[0].clone();
        assert_eq!(Profile::of(&unit, rules).field_radius, 0);
        unit.weapon_list[1] = None;
        assert_eq!(Profile::of(&unit, rules).field_radius, 0);
        assert_eq!(
            Profile::of(rules.object("GGI").unwrap(), rules).field_radius,
            0
        );
    }

    #[test]
    fn an_infantry_wave_cannot_override_an_exposed_allied_foundation() {
        use crate::sim::vera_commander::view::AlliedObject;
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let mut rules = retail.rules;
        rules.set_phobos_for_test(true);
        rules.radiation.use_global_rad_application_delay = true;
        rules.warhead_mut("RadSite").unwrap().verses_f64.fill(1.0);
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 7, 96);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let id = sim.spawn_object("DESO", "Russians", 51, 51, 0, &rules).unwrap();
        let ps = Profiles::new(sim.interner(), &rules);
        let mut unit = engineer_at(id, (51, 51));
        unit.type_id = sim.interner().get("DESO").unwrap();
        unit.kind = Kind::Infantry;
        let mut view = huts_view(120, vec![unit], Vec::new());
        for i in 0..4 {
            view.seen.push(Seen {
                id: 20 + i, owner: InternedId::default(),
                type_id: sim.interner().get("E1").unwrap(), kind: Kind::Infantry,
                cell: (53 + i as u16, 51), hp: 100, on_bridge: false,
                cargo: Vec::new(), invulnerable: false,
            });
        }
        // The yard starts outside the field, but its east edge is inside.
        let yard = sim.interner().get("GACNST").unwrap();
        view.allies.push(AlliedObject {
            cell: (39, 51),
            category: crate::map::entities::EntityCategory::Structure,
            type_id: yard,
        });
        for delay in [1, 0] {
            rules.radiation.application_delay_building = delay;
            let (radius, hurts) = site(&sim, &rules, &ps, view.own[0].type_id, Some(id)).unwrap();
            assert_eq!(radius, 10);
            assert_eq!(hurts(yard) > 0, delay > 0);
            let mut orders = Orders::new(view.owner, 120, 120);
            guard(&sim, &rules, &view, &ps, &mut ArmyState::default(), &mut orders,
                &mut BTreeSet::new());
            let deployed = orders.groups().iter().flatten().any(|e| {
                matches!(e.payload, Command::ToggleInfantryDeploy { entity_id } if entity_id == id)
            });
            assert_eq!(deployed, delay == 0);
        }
    }

    #[test]
    fn a_ship_in_range_allows_a_field_but_traffic_or_a_missile_escape_blocks_it() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let guard_id = sim
            .spawn_object("DESO", "Russians", 51, 51, 0, rules)
            .unwrap();
        let ps = Profiles::new(sim.interner(), rules);
        let key = |name| sim.interner().get(name).unwrap();
        let mut unit = engineer_at(guard_id, (51, 51));
        unit.type_id = key("DESO");
        unit.kind = Kind::Infantry;
        let mut view = huts_view(120, vec![unit], Vec::new());
        view.seen.push(Seen {
            id: 20,
            owner: InternedId::default(),
            type_id: key("BSUB"),
            kind: Kind::Naval,
            cell: (54, 51),
            hp: 500,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
        let deploy = |view: &View, mut state: ArmyState| {
            let mut orders = Orders::new(view.owner, 120, 120);
            guard(
                &sim,
                rules,
                view,
                &ps,
                &mut state,
                &mut orders,
                &mut BTreeSet::new(),
            );
            orders
                .groups()
                .iter()
                .flatten()
                .any(|e| matches!(e.payload, Command::ToggleInfantryDeploy { entity_id } if entity_id==guard_id))
        };
        assert!(deploy(&view, ArmyState::default()));
        let (_, harm) = site(&sim, rules, &ps, key("DESO"), Some(guard_id)).unwrap();
        for name in ["HARV", "CMIN", "SMIN", "DRON"] {
            assert_eq!(harm(key(name)), 0, "{name}");
        }
        assert!(harm(key("SLAV")) > harm(key("HTNK")));
        assert_eq!(harm(key("APOC")), harm(key("HTNK")));
        assert!(harm(key("HTNK")) > 0);
        view.seen[0].type_id = key("SUB");
        assert!(deploy(&view, ArmyState::default()));
        let mut leaving = ArmyState::default();
        leaving.orders.insert(
            guard_id,
            LastOrder {
                kind: evacuation::EVACUATE,
                frame: 100,
                target: 0,
            },
        );
        assert!(!deploy(&view, leaving));
        let mut ally = engineer_at(10, (52, 51));
        ally.type_id = key("E1");
        ally.kind = Kind::Infantry;
        view.own.push(ally);
        assert!(!deploy(&view, ArmyState::default()));
        view.own[1].docked = true;
        view.own[1].type_id = key("MTNK");
        assert!(!deploy(&view, ArmyState::default()));
        view.own[1].type_id = key("ORCA");
        assert!(!deploy(&view, ArmyState::default()));
        view.own[1].airborne = true;
        assert!(deploy(&view, ArmyState::default()));
        view.own[1].airborne = false;
        view.own[0].deployed = true;
        assert!(deploy(&view, ArmyState::default()));
    }
}

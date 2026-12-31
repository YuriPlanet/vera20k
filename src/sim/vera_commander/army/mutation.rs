//! Turn a cheap infantry batch into grinder income in a quiet, cash-poor base.
use super::*;
use super::jobs::Job;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::sim::commander_state::{COLLECT_MUTANTS, MUTATION_TIMEOUT, STAGE_MUTATION};

type Cell = (u16, u16);

// Keep a meaningful minimum even when broke. A smaller rules-defined
// footprint can still be filled, but a blocked site cannot lower the floor.
const MIN_BATCH: usize = 48;
// A remembered site does not reserve a charged superweapon.
// A fallback worker cast has a collection point but no home camp.
const MUTATION_SITE: u8 = 35;
const COLLECT_WORKERS: u8 = 37;
// Tag income trips separately from ordinary boarding and wounded-unit disposal.
const RETURN_PRODUCT: u8 = 42;
// A recruit can still be leaving the barracks, or dispersing while a
// hostile converter charges. Neither move makes it available to the army.
const RESERVE_RECRUIT: u8 = 43;
const SPREAD_RECRUIT: u8 = 44;

fn train_only(eta: i32, collecting: bool) -> bool {
    eta > 2700 || (collecting && eta > 0)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn recruitment_overlaps_collection_without_delaying_a_ready_charge() {
    assert!(train_only(4500, false));
    assert!(train_only(2400, true));
    assert!(!train_only(2400, false));
    assert!(!train_only(0, true));
}

// Training and walking while the weapon charges cost no firing time.
// Use the weapon's own readiness edge. A new recruit, a different camp
// or a change in the balance must never restart the wait.
const READY_LIMIT: u32 = 900;

fn cash_out(arrived: usize, total: usize, capacity: usize, floor: usize, ready_for: u32, can_train: bool) -> bool {
    arrived >= floor && floor > 0 && (
        arrived * 5 >= capacity * 4
        // A large group is ready even if the clearing could fit many
        // more units. Continuous production should not postpone it.
        || (ready_for >= 90 && arrived >= floor.saturating_mul(2) && arrived * 5 >= total * 4)
        || (!can_train && arrived * 10 >= total * 9)
        || (ready_for >= READY_LIMIT / 3 && arrived * 3 >= capacity * 2)
        || ready_for >= READY_LIMIT
    )
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn arrivals_cannot_extend_a_ready_charge() {
    assert!(!cash_out(165, 200, 207, MIN_BATCH, 0, true));
    assert!(cash_out(166, 200, 207, MIN_BATCH, 0, true));
    assert!(!cash_out(138, 205, 207, MIN_BATCH, 299, true));
    assert!(cash_out(138, 206, 207, MIN_BATCH, 300, true));
    assert!(cash_out(120, 143, 207, MIN_BATCH, 90, true));
    assert!(!cash_out(48, 206, 207, MIN_BATCH, READY_LIMIT - 1, true));
    assert!(cash_out(48, 207, 207, MIN_BATCH, READY_LIMIT, true));
    assert!(!cash_out(47, 207, 207, MIN_BATCH, READY_LIMIT, true));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_cash_shortage_never_waives_the_minimum() {
    for n in [0, 9, 13, 26, 42, 47] {
        assert!(!cash_out(n, n, 207, MIN_BATCH, MUTATION_TIMEOUT, false));
    }
    assert!(!cash_out(48, 60, 207, MIN_BATCH, 300, false));
    assert!(cash_out(54, 60, 207, MIN_BATCH, 300, false));
    assert!(cash_out(180, 180, 207, MIN_BATCH, 0, true));
    assert!(cash_out(207, 207, 207, MIN_BATCH, 0, true));
    assert!(cash_out(27, 27, 27, 27, 0, true));
    assert!(!cash_out(24, 24, 24, MIN_BATCH, 0, true));
    assert!(cash_out(187, 190, 207, MIN_BATCH, 0, true));
    assert!(cash_out(186, 190, 207, MIN_BATCH, 0, true));
}

fn warhead(rules: &RuleSet) -> Option<&crate::rules::warhead_type::WarheadType> {
    rules.warhead(if rules.general.mutate_explosion {
        &rules.general.mutate_explosion_warhead
    } else {
        &rules.general.mutate_warhead
    })
}

// Use the whole engine sweep to exclude bystanders. Leave room for the
// infantry subcell offset when picking positions inside the damage radius.
struct Area {
    sweep: Vec<(i16, i16)>,
    places: Vec<(i16, i16)>,
}
impl Area {
    fn read(rules: &RuleSet) -> Option<Self> {
        if !rules.general.mutate_explosion {
            let sweep: Vec<_> = (-1..=1)
                .flat_map(|x| (-1..=1).map(move |y| (x, y)))
                .collect();
            return Some(Self {
                places: sweep.clone(),
                sweep,
            });
        }
        use crate::sim::combat::cell_spread::{area_damage_cells, splash_threshold_leptons};
        let spread = warhead(rules)?.cell_spread_f64;
        if !(1.0..=10.0).contains(&spread) {
            return None;
        }
        let sweep: Vec<_> = area_damage_cells(spread, false).collect();
        let limit = splash_threshold_leptons(spread) - 128;
        let places = sweep
            .iter()
            .copied()
            .filter(|&(x, y)| {
                (i64::from(x).pow(2) + i64::from(y).pow(2)) * 256 * 256 <= limit * limit
            })
            .collect();
        Some(Self { sweep, places })
    }
    fn covers(&self, c: Cell, p: Cell) -> bool {
        let (x, y) = (
            i32::from(p.0) - i32::from(c.0),
            i32::from(p.1) - i32::from(c.1),
        );
        x.abs() <= 11 && y.abs() <= 11 && self.sweep.contains(&(x as i16, y as i16))
    }
    fn cells(&self, c: Cell) -> impl Iterator<Item = Cell> + '_ {
        self.places.iter().filter_map(move |&(x, y)| {
            Some((c.0.checked_add_signed(x)?, c.1.checked_add_signed(y)?))
        })
    }
}

// Recover a formation even when its reservation was lost with the
// previous grinder. Count the safe interior, including infantry subcells.
fn occupied_site(area: &Area, positions: impl Iterator<Item = Cell>, home: Cell,
    floor: usize, valid: impl Fn(Cell) -> bool) -> Option<Cell> {
    let mut hits = BTreeMap::<Cell, usize>::new();
    for cell in positions {
        for &(dx,dy) in &area.places {
            if let (Some(x), Some(y)) = (cell.0.checked_sub_signed(dx), cell.1.checked_sub_signed(dy))
                && x.abs_diff(home.0).max(y.abs_diff(home.1)) <= 24
            {
                *hits.entry((x,y)).or_default() += 1;
            }
        }
    }
    let mut ranked: Vec<_> = hits.into_iter().filter(|&(_, n)| n >= floor).collect();
    ranked.sort_unstable_by_key(|&(at, n)| (std::cmp::Reverse(n), distance_sq(home, at), at));
    ranked.into_iter().map(|(at, _)| at).find(|&at| valid(at))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_safe_formation_survives_a_lost_reservation() {
    let area = Area {sweep: vec![], places: vec![(-1,0),(0,0),(1,0)]};
    let cells = [(11,10),(12,10),(13,10),(12,10),(20,13),(20,13),(21,13)];
    let pick = |min, blocked| occupied_site(&area, cells.into_iter(), (10,10), min, |at| at != blocked);
    assert_eq!(pick(3, (10,10)), Some((12,10)));
    assert_eq!(pick(4, (12,10)), None);
    assert_eq!(pick(5, (10,10)), None);
}

fn slots(c: Cell) -> impl Iterator<Item = Cell> {
    (c.0.saturating_sub(1)..=c.0.saturating_add(1))
        .flat_map(move |x| (c.1.saturating_sub(1)..=c.1.saturating_add(1)).map(move |y| (x, y)))
}

// The stock receiver uses the death animation for InfDeath=9, whose
// MakeInfantry index selects the result. Other effects need their own model.
fn product(rules: &RuleSet) -> Option<&crate::rules::object_type::ObjectType> {
    if rules.ares_form() || rules.phobos() {
        return None;
    }
    let death = warhead(rules)?.inf_death;
    if death != 9 {
        return None;
    }
    let anim = rules.general.infantry_death_anims[death as usize].as_deref()?;
    let index = rules
        .art()
        .anim_config(rules.art().anim_config_handle(anim)?)
        .make_infantry;
    let result = rules.object(
        rules
            .general
            .anim_to_infantry
            .get(usize::try_from(index).ok()?)?,
    )?;
    (result.category == crate::rules::object_type::ObjectCategory::Infantry && result.speed > 0)
        .then_some(result)
}

fn grants(t: &crate::rules::object_type::ObjectType) -> impl Iterator<Item = &String> {
    t.super_weapon.iter().chain(&t.super_weapon2).chain(t.additional_super_weapons())
}

fn converter(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> Option<(InternedId, i32)> {
    let supers = sim.super_weapons().get(&owner)?;
    rules
        .super_weapon_order
        .iter()
        .filter_map(|name| {
            let sw = rules.super_weapon(name)?;
            if sw.kind != SuperWeaponKind::GeneticConverter || sw.use_charge_drain {
                return None;
            }
            let id = sim.interner().get(name)?;
            let inst = supers.get(&id)?;
            (inst.is_active() && !inst.is_suspended()).then(|| {
                (
                    id,
                    if inst.is_ready() {
                        0
                    } else {
                        inst.charge_remaining(sim.session().binary_frame() as i32)
                            .max(1)
                    },
                )
            })
        })
        .min_by_key(|r| r.1)
}

// A scout passing overhead cannot attack the recruits. Only a ground
// threat near the camp should make the whole group change destination.
fn threatened(view: &View, profiles: &Profiles, c: Cell) -> bool {
    danger_near(view, profiles, c, 0)
}

fn danger_near(view: &View, profiles: &Profiles, c: Cell, margin: i32) -> bool {
    view.contacts().any(|u| {
        let d = distance_sq(c, u.cell);
        profiles.get(u.type_id).is_some_and(|p| {
            !p.flies && p.hits_land && !p.only_submerged
                && ((p.crusher && d <= 10 * 10)
                    || (p.hits_ground() && d <= (p.ground_range.clamp(0, 120) + 5 + margin).pow(2)))
        }) || (u.kind.building() && !u.cargo.is_empty() && d <= 15 * 15)
    })
}

fn safe(view: &View, profiles: &Profiles, area: &Area, c: Cell) -> bool {
    !view.allies.iter().any(|u| area.covers(c, u.cell))
        && !threatened(view, profiles, c)
}

fn clear(
    area: &Area,
    sim: &Simulation,
    view: &View,
    avoid: &StructureAvoidance<'_>,
    c: Cell,
    plant: Cell,
    eligible: &[u64],
) -> bool {
    let Some(zone) = reach_at(sim, MovementZone::Infantry, c) else {
        return false;
    };
    !view.allies.iter().any(|u| area.covers(c, u.cell))
        && reaches(sim, zone, plant, 3)
        && !view
            .own
            .iter()
            .any(|u| area.covers(c, u.cell) && !eligible.contains(&u.id))
        && open_cells(area,sim,avoid,c).take(3).count() == 3
}

fn open_cells<'a>(area:&'a Area, sim:&'a Simulation, avoid:&'a StructureAvoidance<'_>, c:Cell) -> impl Iterator<Item=Cell> + 'a {
    let zone = reach_at(sim, MovementZone::Infantry, c);
    area.cells(c).filter(move |&p| zone.is_some_and(|z| reaches(sim,z,p,0))
        && !avoid.cell_has_ground_structure(p) && !bridges::deck_at(sim,p) && !bridges::low_span(sim,p))
}

fn pays(price: i32, refund: i32, clone: bool) -> bool {
    price > 0 && price < refund.saturating_mul(if clone { 2 } else { 1 })
}

// Ordinary movement zones join both banks. A full batch can jam a bridge
// twice, first on the way to the camp and then on the way to the grinder.
fn local_bank(sim: &Simulation, home: Cell) -> BTreeSet<Cell> {
    let mut bank = BTreeSet::new();
    let Some(start) = zone_cell(sim, MovementZone::Infantry, home) else { return bank };
    let Some(reach) = reach_at(sim, MovementZone::Infantry, start) else { return bank };
    let mut todo = vec![start];
    while let Some(at) = todo.pop() {
        if at.0.abs_diff(home.0).max(at.1.abs_diff(home.1)) > 28
            || bank.contains(&at) || bridges::deck_at(sim, at) || bridges::low_span(sim, at)
            || !reaches(sim, reach, at, 0) {
            continue;
        }
        bank.insert(at);
        for (dx,dy) in [(0,1),(0,-1),(1,0),(-1,0)] {
            todo.push((at.0.saturating_add_signed(dx),at.1.saturating_add_signed(dy)));
        }
    }
    bank
}


fn reserve_recruit(u: &mut Own, state: &mut ArmyState, orders: &mut Orders<'_>, frame: u32) {
    state.orders.insert(u.id, LastOrder {
        kind: RESERVE_RECRUIT, target: 0, frame,
    });
    orders.dedicate(u, Job::Conversion);
}

pub(crate) fn manage(
    sim: &Simulation,
    rules: &RuleSet,
    view: &mut View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    roster: &PlayerBuildRoster<'_>,
) -> Option<(i32, i32)> {
    // Renew reservations only for this cycle's eligible recruits. A lost
    // facility, a changed role or Last Stand releases them automatically.
    let mut reserved = BTreeMap::new();
    state.orders.retain(|&id, o| {
        if matches!(o.kind, RESERVE_RECRUIT | SPREAD_RECRUIT) {
            reserved.insert(id, *o);
            return false;
        }
        true
    });
    let owner = view.owner;
    if !sim.session().game_options().super_weapons
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            owner,
            vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
        )
    {
        return None;
    }
    let old = state
        .orders
        .iter()
        .find(|(_, o)| matches!(o.kind, STAGE_MUTATION | COLLECT_MUTANTS | COLLECT_WORKERS | MUTATION_SITE))
        .map(|(&id, &o)| (id, o));
    if let Some((id, _)) = old {
        state.orders.remove(&id);
    }
    let charge = converter(sim, rules, owner);
    if charge.is_none() && old.is_none() && !state.orders.values().any(|o| o.kind == RETURN_PRODUCT) {
        return None;
    }
    let result = product(rules)?;
    let area = &Area::read(rules)?;
    let output = sim.interner().get(&result.id)?;
    let online = |u: &Own| {
        sim.entities()
            .get(u.id)
            .is_some_and(|e| e.building_online() && !e.in_construction_bstate())
    };
    let ty = |u: &Own| sim.interner().object_type(u.type_id, rules);
    let mut plants: Vec<_> = view
        .own
        .iter()
        .filter(|u| {
            u.kind.building()
                && ty(u).is_some_and(|t| t.grinding && (!t.unit_absorb || t.infantry_absorb))
                && online(u)
        })
        .filter(|u| !matches!(u.mission, Some(MissionType::Selling)))
        .map(|u| (u.id, u.cell))
        .collect();
    plants.sort_by_key(|&(id, cell)| (
        old.is_none_or(|(prev, _)| prev != id), distance_sq(cell, view.base_center), id,
    ));
    let &(id, home) = plants.first()?;
    let frame = view.frame;
    let prior = old.filter(|(plant,o)| *plant==id && o.kind != COLLECT_WORKERS).map(|(_, o)| decode_cell_key(o.target));
    if let Some(c)=prior && charge.is_some() {
        state.orders.insert(id,LastOrder{kind:MUTATION_SITE,target:cell_key(c),frame});
    }
    let previous = old;
    let collecting = old.filter(|(_, o)| matches!(o.kind, COLLECT_MUTANTS | COLLECT_WORKERS)
        && frame.saturating_sub(o.frame) <= 900);
    let old = old.filter(|(_, o)| o.kind == STAGE_MUTATION);
    if let Some((_, o)) = collecting {
        state.orders.insert(id, o);
    }
    // The blast identifies new products only briefly. A dispatched unit
    // keeps its own trip, even when training the next batch has started.
    // A grinder can take the whole group at once.
    for u in &mut view.own {
        if u.type_id != output || !orders.jobs.accepts(u.id, Job::Recycling) {
            continue;
        }
        let trip = state.orders.get(&u.id).copied().filter(|l| l.kind == RETURN_PRODUCT);
        let converted = collecting.is_some_and(|(_, o)| {
            let center = decode_cell_key(o.target);
            // A new product starts hunting immediately. Allow for its
            // first steps between the explosion and the next think, but
            // keep the blast footprint and assigned fighters unchanged.
            let just_moved = trip.is_none() && u.mission == Some(MissionType::Hunt)
                && !state.orders.contains_key(&u.id)
                && slots(u.cell).any(|near| slots(near).any(|at| area.covers(center, at)));
            frame.saturating_sub(o.frame) <= 180 && (area.covers(center, u.cell) || just_moved)
        });
        if (trip.is_none() && !converted)
            || (u.in_team && (trip.is_none() || crate::sim::commander_bridge::in_team(sim, u.id)))
        {
            continue;
        }
        let reach = reach_of(sim, profiles, u);
        let Some(&(destination, _)) = plants.iter().filter(|&&(plant, cell)| {
            crate::sim::commander_bridge::accepts_salvage(sim, rules, plant, u.id)
                && reach.is_none_or(|r| reaches(sim, r, cell, 2))
        }).min_by_key(|&&(plant, cell)| (
            trip.is_some_and(|o| o.target != plant), distance_sq(u.cell, cell), plant,
        )) else { continue };
        let en_route = u.mission == Some(MissionType::Eaten)
            && sim.entities().get(u.id).is_some_and(|e| {
                e.navigation.nav_com() == Some(crate::sim::components::NavTargetRef::Object { id: destination })
            });
        if !u.docked && !en_route && trip.is_none_or(|last|
            last.target != destination || frame.saturating_sub(last.frame) >= 90)
        {
            orders.recycle(state, u, destination);
            if let Some(last) = state.orders.get_mut(&u.id)
                && last.kind == ENTER && last.target == destination
            {
                last.kind = RETURN_PRODUCT;
            }
        }
        orders.dedicate(u, Job::Recycling);
    }
    if state.strategy.approach == Approach::LastStand {
        return None;
    }
    let refund = crate::sim::production::prospective_refund(
        rules,
        result,
        sim.houses().get(&owner)?,
        sim.session().rule_policy(),
    );
    if refund <= 0 {
        return None;
    }
    let copies = |t: &crate::rules::object_type::ObjectType| {
        crate::sim::production::expected_infantry_clone(sim, rules, owner, t)
            .is_some_and(|copy| copy.id == t.id)
    };
    let wh = warhead(rules)?;
    let affected = |p: &Profile| {
        !rules.general.mutate_explosion || wh.verses_f64.get(p.armor).is_some_and(|v| *v > 0.0)
    };
    let usable = |p: &Profile| {
        affected(p)
            && p.kind == Kind::Infantry
            && !p.spy
            && !p.c4
            && !p.can_c4
            && !p.detect_disguise
            && !p.flies
            && !p.repairs
            && !p.no_manual_enter
    };
    let eligible = |u: &Own| {
        !u.in_team && !u.on_bridge && !u.invulnerable && !u.docked && !u.deployed
            && u.type_id != output
            && profiles.get(u.type_id).is_some_and(usable)
            && ty(u).is_some_and(|t| {
                !t.not_human && !t.cyborg && pays(sim.cost_of(owner, t, rules), refund, copies(t))
            })
    };
    let Some((weapon, eta)) = charge else {
        // Keep only the existing batch through a brief outage or rebuild.
        // Do not recruit or hold a weapon while the facility is offline.
        let (_, site) = previous.filter(|(plant, o)| *plant == id
            && matches!(o.kind, MUTATION_SITE | STAGE_MUTATION))?;
        let c = decode_cell_key(site.target);
        let since = if site.kind == STAGE_MUTATION { frame } else { site.frame };
        let age = frame.saturating_sub(since);
        let rebuilding = rules.type_array_ids(crate::rules::object_type::ObjectCategory::Building)
            .iter().filter_map(|name| rules.object(name)).any(|t| {
                grants(t)
                    .filter_map(|name| rules.super_weapon(name))
                    .any(|sw| sw.kind == SuperWeaponKind::GeneticConverter && !sw.use_charge_drain
                        && age < sw.recharge_time_frames.max(0) as u32)
                    && (view.own.iter().any(|u| sim.interner().get(&t.id) == Some(u.type_id))
                        || roster.can_build(sim, rules, t))
            });
        if rebuilding && !threatened(view, profiles, c) {
            for u in &mut view.own {
                if reserved.contains_key(&u.id) && eligible(u) && orders.jobs.accepts(u.id, Job::Conversion)
                    && bio_reactors::unassigned(state, u) && !state.wave.contains(&u.id)
                {
                    if site.kind == STAGE_MUTATION {
                        orders.push([Command::Scatter { entity_id: u.id }]);
                    }
                    reserve_recruit(u, state, orders, frame);
                }
            }
            state.orders.insert(id, LastOrder {kind: MUTATION_SITE, frame: since, ..site});
        }
        return None;
    };
    let rival = sim
        .houses()
        .order()
        .iter()
        .copied()
        .filter(|&h| h != owner && !sim.house_alliances().is_allied(sim.interner(), owner, h))
        .filter_map(|h| converter(sim, rules, h).map(|r| r.1))
        .min();
    // A rival winning the charge race makes a dense formation unsafe.
    // It does not remove the need to train or protect the next batch.
    let ready = eta == 0;
    let ready_for = if ready {
        let since = sim.super_weapons().get(&owner)?.get(&weapon)?.ready_tick();
        sim.session().binary_frame().saturating_sub(since.max(0) as u32)
    } else {
        0
    };
    // Even a small lead can disappear between two commander turns.
    let think = sim.houses().get(&owner)?.ai_rules(rules).vera_brain_tuning()
        .map_or(1, |t| t.think_frames.max(1));
    let disperse = rival.is_some_and(|e| e <= eta.saturating_add(think));
    let money = crate::sim::credit_income::available_money(sim.houses(), owner);
    // Construction is paid in installments. Use spendable credits for
    // the next recruit, not the full price of every pending structure.
    let started = old.map_or(frame, |(_, o)| o.frame);
    let recruit = profiles
        .production_candidates(crate::sim::ai_unit_choice::UnitChoiceKind::Infantry)
        .iter()
        .filter_map(|&(index, key, idx)| {
            let t = sim.interner().object_type(key, rules)?;
            let cost = sim.cost_of(owner, t, rules);
            (usable(profiles.profile_at(idx))
                && key != output
                && !t.not_human
                && !t.cyborg
                && pays(cost, refund, copies(t))
                && roster.can_build(sim, rules, t))
            .then_some((index as i32, cost))
        })
        .min_by_key(|r| r.1);
    // The site search uses a square around the grinder. A marching
    // recruit at its outer edge can be more than 32 cells away.
    let rim = area.places.iter().map(|&(x,y)| x.unsigned_abs().max(y.unsigned_abs()))
        .max().unwrap_or(0);
    let mut group: Vec<_> = view
        .own
        .iter()
        .filter(|u| {
            eligible(u) && orders.jobs.accepts(u.id, Job::Conversion)
                && !state.wave.contains(&u.id)
                && bio_reactors::unassigned(state, u)
                && (reserved.contains_key(&u.id)
                    || bio_reactors::idle_at_home(view, state, u, 32)
                    // A factory exit or rally move has no commander order.
                    || (matches!(u.mission, Some(MissionType::Move | MissionType::Guard
                            | MissionType::AreaGuard | MissionType::Stop))
                        && !state.orders.contains_key(&u.id) && !u.deployed
                        && (distance_sq(home, u.cell) <= 32 * 32
                            || home.0.abs_diff(u.cell.0).max(home.1.abs_diff(u.cell.1)) <= 24 + rim))
                    || (matches!(u.mission, Some(MissionType::Move | MissionType::Guard
                            | MissionType::AreaGuard | MissionType::Stop))
                        && prior.is_some_and(|c| area.covers(c, u.cell))))
        })
        .map(|u| u.id)
        .collect();
    let avoid = StructureAvoidance::new(sim, rules, view, profiles);
    let floor = MIN_BATCH.min(area.places.len() * 3);
    // Damage visits each cell of a foundation, not just the anchor.
    let clear_foundations = |c: Cell| !rules.general.mutate_explosion || !area.sweep
        .iter().filter_map(|&(x, y)| Some((c.0.checked_add_signed(x)?, c.1.checked_add_signed(y)?)))
        .any(|at| avoid.cell_has_ground_structure(at));
    // Moving bystanders can delay a launch but must not move the camp.
    // Replan only after a threat, lost access or a permanent obstruction.
    let open_site = |c| reach_at(sim, MovementZone::Infantry, c)
        .is_some_and(|zone| reaches(sim, zone, home, 3))
        && clear_foundations(c)
        && !view.own.iter().any(|u| u.kind.building() && area.covers(c,u.cell))
        && !view.allies.iter().any(|u| u.category == crate::map::entities::EntityCategory::Structure && area.covers(c,u.cell))
        && open_cells(area, sim, &avoid, c).take(floor.div_ceil(3)).count() * 3 >= floor;
    let usable_site = |c| open_site(c) && !threatened(view, profiles, c);
    let assembled = |c| group.iter().filter(|&&uid| view.unit(uid)
        .is_some_and(|u| area.covers(c,u.cell))).count();
    // If a new threat arrives on the release frame, spend the charge
    // on the assembled group before considering a different camp.
    let exposed = prior.is_some_and(|c| ready && open_site(c) && threatened(view, profiles, c)
        && assembled(c) >= floor);
    let valid = |c| usable_site(c) && clear(area, sim, view, &avoid, c, home, &group);
    let center = prior.filter(|&c| exposed || usable_site(c))
        .or_else(|| prior.and_then(|old| {
            // A new foundation can clip the rim. Keep the largest
            // reachable part of the formation at its existing positions.
            slots(old).filter(|&at| at != old && usable_site(at))
                .filter_map(|at| {
                    let n = assembled(at);
                    (n >= floor).then_some((n, std::cmp::Reverse(distance_sq(at, old)), at))
                }).max().map(|(_,_,at)| at)
        }))
        .or_else(|| {
            if group.len() < floor { return None; }
            let bank = local_bank(sim, home);
            occupied_site(area, group.iter().filter_map(|&id| view.unit(id).map(|u| u.cell)),
                home, floor, |at| bank.contains(&at) && valid(at))
        })
        .or_else(|| {
            let bank = local_bank(sim, home);
            (3u16..=24)
                .flat_map(|r| {
                    (home.0.saturating_sub(r)..=home.0.saturating_add(r)).flat_map(move |x| {
                        (home.1.saturating_sub(r)..=home.1.saturating_add(r)).filter_map(move |y| {
                            (x.abs_diff(home.0).max(y.abs_diff(home.1)) == r).then_some((x, y))
                        })
                    })
                })
                .filter(|&c| bank.contains(&c) && valid(c))
                .take(192)
                // Prefer breathing room when choosing a new site. An
                // approaching launcher should not move it one cell per think.
                .max_by_key(|&c| {
                    let cells = open_cells(area, sim, &avoid, c).count();
                    let margin = [12, 8, 4].into_iter()
                        .find(|&m| !danger_near(view, profiles, c, m))
                        .unwrap_or(0);
                    (
                        cells * 10 >= area.places.len() * 9,
                        margin,
                        cells,
                        std::cmp::Reverse(distance_sq(home, c)),
                    )
                })
        });
    if let Some(c) = center {
        if collecting.is_none() {
            state.orders.insert(id, LastOrder{kind:MUTATION_SITE,target:cell_key(c),frame});
        }
        group.retain(|&uid| {
            view.unit(uid)
                .and_then(|u| reach_of(sim, profiles, u))
                .is_some_and(|r| reaches(sim, r, c, 0))
        });
        group.sort_by_key(|&uid| view.unit(uid).map(|u| distance_sq(u.cell, c)));
    }
    // Train for the next charge during collection. Keep recruits out of
    // the blast area until the final minute, and start the assembly timeout
    // only when they actually receive movement orders.
    let wait = |view: &mut View, state: &mut ArmyState, orders: &mut Orders<'_>, limit: usize| {
        let keep: BTreeSet<_> = group.iter()
            .filter(|uid| center.is_some() || reserved.contains_key(*uid))
            .take(limit).copied().collect();
        // A barracks rally can pack the group even without explicit
        // assembly orders. Assign separate waiting cells on this bank.
        let spread = (disperse || rival.is_some_and(|e| e <= 450))
            && keep.len() >= 3 && old.is_none();
        let mut waiting = BTreeMap::new();
        if spread {
            let avoid = StructureAvoidance::new(sim, rules, view, profiles);
            let mut used = BTreeSet::new();
            for &uid in &keep {
                if let Some(o) = reserved.get(&uid).filter(|o| o.kind == SPREAD_RECRUIT) {
                    let at = decode_cell_key(o.target);
                    if !avoid.cell_has_ground_structure(at) && !threatened(view, profiles, at)
                        && used.insert(at) {
                        waiting.insert(uid, *o);
                    }
                }
            }
            if waiting.len() < keep.len() {
                let mut free: BTreeSet<_> = local_bank(sim, home).into_iter()
                    .filter(|at| at.0 % 3 == 0 && at.1 % 3 == 0 && !used.contains(at)
                        && distance_sq(home, *at) <= 24 * 24
                        && !avoid.cell_has_ground_structure(*at)
                        && !threatened(view, profiles, *at))
                    .collect();
                for &uid in &keep {
                    if waiting.contains_key(&uid) { continue; }
                    let Some(u) = view.unit(uid) else { continue };
                    let Some(&at) = free.iter().min_by_key(|&&at| distance_sq(u.cell, at))
                        else { break };
                    free.remove(&at);
                    waiting.insert(uid, LastOrder { kind: SPREAD_RECRUIT, target: cell_key(at), frame });
                }
            }
        }
        for u in &mut view.own {
            if !keep.contains(&u.id) { continue; }
            if let Some(mut o) = waiting.remove(&u.id) {
                let at = decode_cell_key(o.target);
                if distance_sq(u.cell, at) > 1 && (o.frame == frame
                    || (u.mission != Some(MissionType::Move) && frame.saturating_sub(o.frame) >= 90))
                {
                    orders.move_to_exact(state, u, at);
                    o.frame = frame;
                }
                state.orders.insert(u.id, o);
                orders.dedicate(u, Job::Conversion);
            } else {
                if old.is_some() {
                    orders.push([Command::Scatter { entity_id: u.id }]);
                }
                reserve_recruit(u, state, orders, frame);
            }
        }
    };
    let Some(c) = center else {
        // Keep the previous cohort during a short interruption. Never
        // train into an unsafe site or reset the timeout on every think.
        if let Some((_, last)) = previous && collecting.is_none() {
            let since = if last.kind == STAGE_MUTATION { frame } else { last.frame };
            if frame.saturating_sub(since) < MUTATION_TIMEOUT {
                state.orders.insert(id, LastOrder {kind: MUTATION_SITE, frame: since, ..last});
                wait(view, state, orders, reserved.len());
            } else {
                state.orders.remove(&id);
            }
        }
        return None;
    };
    if (!ready && disperse) || train_only(eta, collecting.is_some()) {
        let capacity = open_cells(area, sim, &avoid, c).count() * 3;
        wait(view, state, orders, capacity);
        return (group.len() < capacity).then_some(recruit).flatten();
    }
    let can_train = recruit.is_some_and(|(_,cost)| cost <= money);
    let short = group.len() < floor;
    if ready
        && short && !can_train
    {
        let workers: Vec<_> = view
            .own
            .iter()
            .filter(|u| {
                !u.in_team
                    && !u.on_bridge
                    && orders.jobs.accepts(u.id, Job::Conversion)
                    && ty(u).is_some_and(|t| t.slaved)
                    && profiles.get(u.type_id).is_some_and(affected)
                    && distance_sq(u.cell, home) <= 32 * 32
            })
            .map(|u| u.cell)
            .collect();
        if let Some((_, c)) = workers
            .iter()
            .copied()
            .flat_map(slots)
            .map(|c| {
                (
                    workers
                        .iter()
                        .filter(|&&p| area.cells(c).any(|q| q == p))
                        .count(),
                    c,
                )
            })
            .filter(|&(n, c)| {
                n >= floor
                    && clear_foundations(c)
                    && safe(view, profiles, area, c)
                    && ground_connected(sim, home, c)
                    && !view.own.iter().any(|u| {
                        area.covers(c, u.cell)
                            && !ty(u).is_some_and(|t| t.slaved)
                            && (u.category == crate::map::entities::EntityCategory::Infantry
                                || rules.general.mutate_explosion
                                    && profiles.get(u.type_id).is_some_and(affected))
                    })
            })
            .max()
        {
            orders.launch_super_weapon(weapon, c);
            state.orders.insert(
                id,
                LastOrder {
                    kind: COLLECT_WORKERS,
                    target: cell_key(c),
                    frame,
                },
            );
            return None;
        }
    }
    if short && !can_train && old.is_none() && reserved.is_empty() {
        return None;
    }
    let cells: Vec<_> = open_cells(area,sim,&avoid,c).collect();
    let mut counts = vec![0usize; cells.len()];
    let capacity = cells.len() * 3;
    let mut arrived = 0;
    for &uid in &group {
        if let Some(i) = view
            .unit(uid)
            .and_then(|u| cells.iter().position(|&p| u.cell == p))
        {
            counts[i] += 1;
            arrived += 1;
        }
    }
    // A friendly tank can be immune to this particular blast. Unknown
    // armor, vulnerable allies and unrelated troops still veto the shot.
    let immune = |key| rules.general.mutate_explosion && profiles.get(key)
        .is_some_and(|p| wh.verses_f64.get(p.armor) == Some(&0.0));
    let safe_blast = |at| {
        !view.allies.iter().any(|u| area.covers(at, u.cell) && !immune(u.type_id))
            && !view.own.iter().any(|u| area.covers(at, u.cell)
                && !group.contains(&u.id)
                && !immune(u.type_id)
                && !ty(u).is_some_and(|t| t.slaved && !u.invulnerable && !u.on_bridge))
    };
    let unobstructed = safe_blast(c);
    // Once the minimum batch is in place, do not lose the charge waiting
    // for stragglers while the last provider is being destroyed.
    let urgent = || {
        let providers = view.own.iter().filter(|u| u.kind.building() && online(u)
            && ty(u).is_some_and(|t| grants(t).any(|s| sim.interner().get(s) == Some(weapon))));
        let mut health = providers.filter_map(|u| profiles.get(u.type_id)
            .map(|p| u.hp.saturating_mul(2) <= p.hp));
        rival.is_some_and(|due| due <= 450)
            || (health.next() == Some(true) && health.all(|damaged| damaged))
    };
    // If a bystander blocks the edge, shift only the aim. Never walk
    // the whole group to a new camp to clear one infantry subcell.
    let mut aim = None;
    if ready && group.len() >= floor {
        let urgent = exposed || urgent();
        let worthwhile = |n| n >= floor && (urgent
            || cash_out(n, group.len(), capacity, floor, ready_for, can_train));
        if unobstructed && worthwhile(arrived) {
            aim = Some(c);
        } else if !unobstructed && (urgent || ready_for >= READY_LIMIT / 3) {
            let positions: Vec<_> = group.iter().filter_map(|&id| view.unit(id).map(|u| u.cell)).collect();
            aim = slots(c)
                .filter(|&at| at != c && safe_blast(at) && usable_site(at))
                .filter_map(|at| {
                    let n = open_cells(area, sim, &avoid, at)
                        .map(|cell| positions.iter().filter(|&&p| p == cell).count())
                        .sum::<usize>();
                    worthwhile(n).then_some((n, std::cmp::Reverse(distance_sq(c, at)), at))
                })
                .max()
                .map(|(_, _, at)| at);
        }
    }
    if let Some(aim) = aim {
        orders.launch_super_weapon(weapon, aim);
        for u in &mut view.own {
            if group.contains(&u.id) && area.covers(aim, u.cell) {
                orders.dedicate(u, Job::Conversion);
            }
        }
        state.orders.insert(
            id,
            LastOrder {
                kind: COLLECT_MUTANTS,
                target: cell_key(aim),
                frame,
            },
        );
        return None;
    }
    if ready && rival.is_some_and(|due| due <= 450) {
        // An immediate cast was unsafe or too small. Keep the recruits
        // apart until the hostile charge has actually been used.
        wait(view, state, orders, capacity);
        return (group.len() < capacity).then_some(recruit).flatten();
    }
    // An undersized batch can keep walking without blocking offensive
    // targeting. Reselect an obstructed camp after the same deadline.
    if ready && ready_for >= READY_LIMIT {
        if !unobstructed {
            state.orders.remove(&id);
        }
    } else {
        state.orders.insert(
            id,
            LastOrder {
                kind: STAGE_MUTATION,
                target: cell_key(c),
                frame: started,
            },
        );
    }
    // Reserve destinations already assigned to moving recruits before
    // filling free subcells. Do not give a moving soldier a new waypoint
    // just because another soldier arrived first.
    let mut booked = BTreeSet::new();
    for &uid in &group {
        if let Some(u) = view.unit(uid)
            && !cells.contains(&u.cell)
            && let Some(o) = reserved.get(&uid)
            && o.kind == RESERVE_RECRUIT && o.target != 0
            && let Some(i) = cells.iter().position(|&p| p == decode_cell_key(o.target))
            && counts[i] < 3
            && (u.mission == Some(MissionType::Move) || frame.saturating_sub(o.frame)<90)
        {
            counts[i]+=1;
            booked.insert(uid);
            state.orders.insert(uid, *o);
        }
    }
    for u in &mut view.own {
        if !group.contains(&u.id) {
            continue;
        }
        if !booked.contains(&u.id) && !cells.contains(&u.cell) {
            let Some(i) = (0..cells.len())
                .filter(|&i| counts[i] < 3)
                .min_by_key(|&i| {
                    (
                        counts[i],
                        distance_sq(c, cells[i]),
                        distance_sq(u.cell, cells[i]),
                    )
                })
            else {
                continue;
            };
            counts[i] += 1;
            orders.move_to_exact(state, u, cells[i]);
            // Remember the individual destination independently of the
            // Grinder. If it falls, the surviving site inherits the group.
            if let Some(o) = state.orders.get_mut(&u.id) && o.kind == MOVE {
                o.kind = RESERVE_RECRUIT;
            }
        }
        if cells.contains(&u.cell) {
            // A soldier crossing the camp can still be following an
            // old rally or an earlier site. Stop only that outgoing leg.
            if u.mission == Some(MissionType::Move)
                && let Some(crate::sim::components::NavTargetRef::Cell {rx,ry}) =
                    sim.entities().get(u.id).and_then(|e| e.navigation.nav_com())
                && !cells.contains(&(rx,ry))
                && !reserved.get(&u.id).is_some_and(|o| o.kind == RESERVE_RECRUIT && o.target == 0)
            {
                orders.push([Command::Stop { entity_id: u.id }]);
            }
            reserve_recruit(u, state, orders, frame);
        } else {
            orders.dedicate(u, Job::Conversion);
        }
    }
    (group.len() < capacity).then_some(recruit).flatten()
}

#[cfg(all(test, tests_sim_commander))]
mod mutation_income {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::credit_income::{add_credits, available_money};
    use crate::sim::superweapon::SuperWeaponInstance;
    fn fixture() -> RuleSet {
        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]
0=Americans
1=Russians
[General]
InfantryMutate=CONVERT
AnimToInfantry=HULK
[SpecialWeapons]
MutateWarhead=CHANGE
MutateExplosion=no
MutateExplosionWarhead=BURST
[Warheads]
0=CHANGE
1=BURST
[BURST]
InfDeath=9
CellSpread=5
PercentAtMax=1
Verses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%
[CHANGE]
InfDeath=9
[AircraftTypes]
0=FLYOVER
[FLYOVER]
Primary=Gun
Strength=200
Speed=10
[InfantryTypes]
0=LINE
1=HULK
2=WORK
[Gun]
Damage=50
ROF=40
Range=5
Warhead=CHANGE
Projectile=Ball
[Ball]
AG=yes
[LINE]
Primary=Gun
Cost=100
Speed=4
Strength=100
[HULK]
Cost=600
Soylent=250
Speed=6
Strength=200
[WORK]
Slaved=yes
Speed=4
Strength=100
[BuildingTypes]
0=RECYCLE
1=GENE
[GENE]
Strength=800
SuperWeapon=CONVERTER
[RECYCLE]
Strength=500
Grinding=yes
[SuperWeaponTypes]
0=CONVERTER
[CONVERTER]
Type=GeneticConverter
RechargeTime=5
",
        ))
        .unwrap();
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
            "[CONVERT]\nMakeInfantry=0\nRate=900\n",
        ));
        art.bind_anim_frame_count_for_test("CONVERT", 20);
        rules.replace_art_registry_for_test(art);
        rules
    }
    #[test]
    fn renamed_effect_and_refund() {
        let mut rules = fixture();
        assert_eq!(product(&rules).unwrap().id, "HULK");
        assert!(!pays(200, 150, false));
        assert!(pays(200, 150, true));
        assert!(!pays(200, 100, true));
        assert_eq!(Area::read(&rules).unwrap().places.len(), 9);
        rules.general.mutate_explosion = true;
        assert_eq!(product(&rules).unwrap().id, "HULK");
        assert!(Area::read(&rules).unwrap().places.len() > 50);
        rules.general.mutate_explosion_warhead.clear();
        assert!(product(&rules).is_none());
    }
    #[test]
    fn retail_uses_the_explosion_and_grinder_price() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        assert!(rules.general.mutate_explosion);
        assert_eq!(Area::read(&rules).unwrap().places.len(), 69);
        let output = product(&rules).unwrap();
        assert_eq!(output.id, "BRUTE");
        assert_eq!(output.soylent, 250);
        assert!(pays(
            rules.object("INIT").unwrap().cost,
            output.soylent,
            true
        ));
    }

    #[test]
    fn a_ready_batch_can_fire_even_when_the_rival_is_ready() {
        for burst in [true, false] {
            run_conversion(burst, false);
        }
    }
    #[test]
    fn a_late_product_keeps_its_trip_after_the_collection_window() {
        let rules = fixture();
        let mut sim = rival_arena_with_size(&rules, 5, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test().game_options_mut_for_test().super_weapons = true;
        let owner = sim.interner().get("Russians").unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let plant = sim.spawn_object("RECYCLE", "Russians", 12, 12, 0, &rules).unwrap();
        let late = sim.spawn_object("HULK", "Russians", 25, 26, 0, &rules).unwrap();
        let other = sim.spawn_object("HULK", "Russians", 25, 28, 0, &rules).unwrap();
        let mut view = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
        view.frame = 1200;
        let mut state = ArmyState::default();
        state.orders.insert(plant, LastOrder {kind: COLLECT_MUTANTS, target: cell_key((18,18)), frame: 1});
        state.orders.insert(late, LastOrder {kind: RETURN_PRODUCT, target: plant, frame: 90});
        let mut orders = Orders::new(owner, 1200, 1200);
        manage(&sim, &rules, &mut view, &profiles, &mut state, &mut orders,
            &PlayerBuildRoster::of(&sim, &rules, owner));
        assert!(orders.held(late));
        assert!(!orders.held(other));
        assert_eq!(state.orders[&late].frame, 1200);
        assert_eq!(orders.groups().len(), 1);
        let spare = sim.spawn_object("RECYCLE", "Russians", 28, 24, 0, &rules).unwrap();
        let mut view = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
        view.own.retain(|u| u.id != plant);
        view.frame = 1230;
        let mut orders = Orders::new(owner, 1230, 1230);
        manage(&sim, &rules, &mut view, &profiles, &mut state, &mut orders,
            &PlayerBuildRoster::of(&sim, &rules, owner));
        assert_eq!(state.orders[&late].target, spare);
        assert_eq!(state.orders[&late].kind, RETURN_PRODUCT);
        assert_eq!(orders.groups().len(), 1);
        assert!(!orders.held(other));
    }

    #[test]
    fn fresh_products_that_walk_off_the_edge_are_still_collected() {
        let mut rules = fixture();
        rules.general.mutate_explosion = false;
        let mut sim = rival_arena_with_size(&rules, 5, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test().game_options_mut_for_test().super_weapons = true;
        let owner = sim.interner().get("Russians").unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let plant = sim.spawn_object("RECYCLE", "Russians", 12, 12, 0, &rules).unwrap();
        let late = sim.spawn_object("HULK", "Russians", 20, 18, 0, &rules).unwrap();
        let guard = sim.spawn_object("HULK", "Russians", 20, 19, 0, &rules).unwrap();
        let mut v = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
        v.frame = 90;
        v.own.iter_mut().find(|u| u.id == late).unwrap().mission = Some(MissionType::Hunt);
        let mut state = ArmyState::default();
        state.orders.insert(plant, LastOrder {kind: COLLECT_MUTANTS, target: cell_key((18,18)), frame: 1});
        let mut orders = Orders::new(owner, 90, 90);
        manage(&sim, &rules, &mut v, &profiles, &mut state, &mut orders,
            &PlayerBuildRoster::of(&sim, &rules, owner));
        assert!(orders.held(late));
        assert!(!orders.held(guard));
    }

    #[test]
    fn workers_need_no_training_or_move_orders() {
        run_conversion(true, true);
    }
    #[test]
    fn the_camp_uses_the_real_land_weapon_not_the_disguise_tool() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]
0=Americans
1=Russians
[Warheads]
0=Mask
1=Shell
[Mask]
MakesDisguise=yes
Verses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%
[Shell]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[Selector]
Damage=1
ROF=100
Range=-2
Projectile=Ball
Warhead=Mask
[Gun]
Damage=50
ROF=20
Range=5
Projectile=Ball
Warhead=Shell
[Ball]
AG=yes
[InfantryTypes]
0=ACTOR
1=RIFLE
[ACTOR]
Primary=Selector
Strength=100
Speed=4
[RIFLE]
Primary=Selector
Secondary=Gun
Strength=100
Speed=4
[VehicleTypes]
0=TORPEDO
[TORPEDO]
Naval=yes
LandTargeting=1
Primary=Gun
Strength=300
Speed=6
",
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 5, 80);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let profile = |key| profiles.get(sim.interner().get(key).unwrap()).unwrap();
        assert!(!profile("ACTOR").hits_ground());
        assert_eq!(profile("RIFLE").ground_range, 5);
        assert!(profile("TORPEDO").hits_ground());
        sim.spawn_object("RIFLE", "Russians", 12, 12, 0, &rules).unwrap();
        for (name, x) in [("ACTOR", 18), ("TORPEDO", 19), ("RIFLE", 52)] {
            let id = sim.spawn_object(name, "Americans", x, 18, 0, &rules).unwrap();
            let view = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
            assert!(view.contacts().any(|u| u.id == id));
            assert!(!threatened(&view, &profiles, (18, 18)));
            assert_eq!(threatened(&view, &profiles, (50, 18)), name == "RIFLE");
        }
    }

    #[test]
    fn only_nearby_ground_threats_displace_the_camp() {
        let rules = fixture();
        let mut sim = rival_arena_with_size(&rules, 5, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        sim.spawn_object("RECYCLE", "Russians", 12, 12, 0, &rules).unwrap();
        for (i, name) in ["FLYOVER", "WORK", "LINE"].into_iter().enumerate() {
            let id = sim.spawn_object(name, "Americans", 18 + i as u16, 18, 0, &rules).unwrap();
            let view = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
            assert!(view.contacts().any(|u| u.id == id));
            assert_eq!(threatened(&view, &profiles, (18,18)), i == 2);
        }
    }

    #[test]
    fn a_faster_rival_delays_assembly_without_releasing_the_recruits() {
        let rules = fixture();
        let mut sim = rival_arena_with_size(&rules, 5, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test().game_options_mut_for_test().super_weapons = true;
        let owner = sim.interner().get("Russians").unwrap();
        let rival = sim.interner().get("Americans").unwrap();
        let sw = sim.interner().get("CONVERTER").unwrap();
        let plant = sim.spawn_object("RECYCLE", "Russians", 12, 12, 0, &rules).unwrap();
        sim.spawn_object("GENE", "Russians", 10, 10, 0, &rules).unwrap();
        let recruit = sim.spawn_object("LINE", "Russians", 14, 13, 0, &rules).unwrap();
        let guard = sim.spawn_object("LINE", "Russians", 14, 14, 0, &rules).unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let mut state = ArmyState::default();
        state.guard.push(guard);
        let arm = |s: &mut Simulation, h, eta, suspended| {
            let mut inst = SuperWeaponInstance::new(sw, h, 0);
            inst.set_is_active_for_test(true);
            inst.set_charge_start_tick_for_test(0);
            inst.set_charge_duration_for_test(eta);
            inst.set_is_suspended_for_test(suspended);
            crate::sim::commander_bridge::fixtures::insert_super_weapon(s, h, sw, inst);
        };
        arm(&mut sim, owner, 1400, false);
        arm(&mut sim, rival, 400, false);
        let run = |s: &Simulation, st: &mut ArmyState, frame| {
            let mut v = View::read(s, &rules, &profiles, owner, false, true).unwrap();
            v.frame = frame;
            for u in &mut v.own {
                if u.id == recruit || u.id == guard {
                    u.mission = Some(if frame == 0 { MissionType::Move } else { MissionType::AreaGuard });
                }
            }
            let mut orders = Orders::new(owner, 0, frame);
            manage(s, &rules, &mut v, &profiles, st, &mut orders,
                &PlayerBuildRoster::of(s, &rules, owner));
            assert!(!orders.held(guard));
            assert_eq!(v.unit(recruit).unwrap().in_team, orders.held(recruit));
            (orders.held(recruit), orders.into_groups())
        };
        let (held, waiting) = run(&sim, &mut state, 0);
        assert!(held && waiting.is_empty());
        assert_eq!(state.orders[&plant].kind, MUTATION_SITE);
        assert_eq!(state.orders[&recruit].kind, RESERVE_RECRUIT);
        arm(&mut sim, owner, 1400, true);
        let mut outage = state.clone();
        assert!(run(&sim, &mut outage, 30).0);
        assert!(!run(&sim, &mut outage, 5000).0);
        assert!(!outage.orders.contains_key(&recruit));
        arm(&mut sim, owner, 1400, false);
        arm(&mut sim, rival, 4500, false);
        let (held, _) = run(&sim, &mut state, 60);
        assert!(held);
        assert_eq!(state.orders[&plant].kind, STAGE_MUTATION);
        state.strategy.approach = Approach::LastStand;
        assert!(!run(&sim, &mut state, 90).0);
    }

    fn run_conversion(burst: bool, workers: bool) {
        let mut rules = fixture();
        rules.general.mutate_explosion = burst;
        let mut sim = rival_arena_with_size(&rules, 5, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .super_weapons = true;
        let owner = sim.interner().get("Russians").unwrap();
        let rival = sim.interner().get("Americans").unwrap();
        let sw = sim.interner().get("CONVERTER").unwrap();
        let arm = |s: &mut Simulation, h| {
            let mut inst = SuperWeaponInstance::new(sw, h, 0);
            inst.set_is_active_for_test(true);
            inst.set_is_ready_for_test(true);
            crate::sim::commander_bridge::fixtures::insert_super_weapon(s, h, sw, inst);
        };
        arm(&mut sim, owner);
        let balance = available_money(sim.houses(), owner);
        add_credits(sim.houses_mut_for_test(), owner, 500 - balance);
        crate::sim::commander_bridge::fixtures::set_base_center(
            sim.houses_mut_for_test().get_mut(&owner).unwrap(),
            (12, 12),
        );
        let plant = sim
            .spawn_object("RECYCLE", "Russians", 12, 12, 0, &rules)
            .unwrap();
        let area = Area::read(&rules).unwrap();
        let positions: Vec<_> = if workers {
            slots((18, 18)).collect()
        } else {
            area.cells((18, 18)).flat_map(|cell| [cell; 3]).collect()
        };
        let count = positions.len() as i32;
        assert_eq!(
            count,
            if workers {
                9
            } else if burst {
                207
            } else {
                27
            }
        );
        for (x, y) in positions {
            sim.spawn_object(
                if workers { "WORK" } else { "LINE" },
                "Russians",
                x,
                y,
                0,
                &rules,
            )
            .unwrap();
        }
        let profiles = Profiles::new(sim.interner(), &rules);
        if !workers && burst {
            let mut charging = SuperWeaponInstance::new(sw, owner, 0);
            charging.set_is_active_for_test(true);
            charging.set_charge_start_tick_for_test(0);
            charging.set_charge_duration_for_test(4500);
            crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, sw, charging);
            assert!(converter(&sim,&rules,owner).unwrap().1>2700);
            let mut v=View::read(&sim,&rules,&profiles,owner,false,true).unwrap();
            let mut orders=Orders::new(owner,0,0);
            let mut s=ArmyState::default();
            let next=manage(&sim,&rules,&mut v,&profiles,&mut s,&mut orders,
                &PlayerBuildRoster::of(&sim,&rules,owner));
            assert!(next.is_none());
            assert!(v.own.iter().any(|u|u.in_team && orders.held(u.id)));
            assert!(orders.groups().is_empty());
            assert_eq!(s.orders[&plant].kind, MUTATION_SITE);
            arm(&mut sim,owner);
        }
        let run = |sim: &Simulation, state: &mut ArmyState| {
            let mut v = View::read(sim, &rules, &profiles, owner, false, true).unwrap();
            let mut orders = Orders::new(owner, 0, 0);
            manage(
                sim,
                &rules,
                &mut v,
                &profiles,
                state,
                &mut orders,
                &PlayerBuildRoster::of(sim, &rules, owner),
            );
            orders.into_groups()
        };
        let mut state = ArmyState::default();
        state.orders.insert(
            plant,
            LastOrder {
                kind: STAGE_MUTATION,
                target: cell_key((18, 18)),
                frame: 0,
            },
        );
        if workers {
            state.orders.clear();
            assert!(run(&sim, &mut state).iter().flatten().all(|e| !matches!(e.payload, Command::LaunchSuperWeapon { .. })));
            state.orders.clear();
            let balance = available_money(sim.houses(), owner);
            add_credits(sim.houses_mut_for_test(), owner, -balance);
            assert!(run(&sim, &mut state).iter().flatten().all(|e| !matches!(e.payload, Command::LaunchSuperWeapon { .. })));
            state.orders.clear();
            for (x, y) in area.cells((18, 18)).filter(|p| !slots((18,18)).any(|q| q == *p)).take(MIN_BATCH - 9) {
                sim.spawn_object("WORK", "Russians", x, y, 0, &rules).unwrap();
            }
            let balance = available_money(sim.houses(), owner);
            add_credits(sim.houses_mut_for_test(), owner, -balance);
            let groups = run(&sim, &mut state);
            assert_eq!(groups.iter().flatten().count(), 1);
            assert!(matches!(
                groups[0][0].payload,
                Command::LaunchSuperWeapon { .. }
            ));
            return;
        }
        if !burst {
            let mut staging = ArmyState::default();
            // Without a reservation, all 27 legal places are already
            // occupied. Recover the site and spend this charge in place.
            let first = run(&sim, &mut staging);
            assert!(first.iter().flatten().all(|e| !matches!(e.payload, Command::Move { .. })));
            assert!(first.iter().flatten().any(|e| matches!(e.payload, Command::LaunchSuperWeapon { .. })));
            assert_eq!(staging.orders[&plant].kind, COLLECT_MUTANTS);
            assert_eq!(staging.orders[&plant].target, cell_key((18,18)));
        }
        if burst {
            // A vulnerable ally on the fringe changes only the aim.
            // One at the center vetoes all of the neighboring shots.
            for (cell, cast) in [((18, 18), false), ((23, 18), true)] {
                let mut timed = sim.clone();
                timed.session_mut_for_test().set_binary_frame_for_test(READY_LIMIT);
                let mut v = View::read(&timed, &rules, &profiles, owner, false, true).unwrap();
                v.allies.push(crate::sim::vera_commander::view::AlliedObject {
                    cell,
                    category: crate::map::entities::EntityCategory::Infantry,
                    type_id: sim.interner().get("LINE").unwrap(),
                });
                let mut pending = Orders::new(owner, 0, v.frame);
                manage(&timed, &rules, &mut v, &profiles, &mut state.clone(), &mut pending,
                    &PlayerBuildRoster::of(&timed, &rules, owner));
                let aim = pending.groups().iter().flatten().find_map(|e| match e.payload {
                    Command::LaunchSuperWeapon { target_rx, target_ry, .. } => Some((target_rx, target_ry)),
                    _ => None,
                });
                assert_eq!(aim.is_some(), cast);
                assert!(aim.is_none_or(|at| !area.covers(at, cell)));
            }
            // An unrelated passer-by temporarily occupies the center.
            // No new orders for the entire group, no collateral damage.
            let mut v = View::read(&sim,&rules,&profiles,owner,false,true).unwrap();
            v.own.iter_mut().find(|u|u.cell==(18,18)).unwrap().in_team=true;
            let mut pending=Orders::new(owner,0,0);
            manage(&sim,&rules,&mut v,&profiles,&mut state,&mut pending,
                &PlayerBuildRoster::of(&sim,&rules,owner));
            assert_eq!(state.orders[&plant].target,cell_key((18,18)));
            assert!(pending.groups().is_empty());
            let mut blocked = state.clone();
            let mut timed = sim.clone();
            timed.session_mut_for_test().set_binary_frame_for_test(READY_LIMIT);
            // The battle clock can lag the native charge clock after loadout.
            v.frame = READY_LIMIT - 319;
            manage(&timed,&rules,&mut v,&profiles,&mut blocked,&mut pending,
                &PlayerBuildRoster::of(&timed,&rules,owner));
            assert!(!blocked.orders.contains_key(&plant));
        }
        let mut guarded = state.clone();
        let groups = run(&sim, &mut state);
        assert!(groups.iter().flatten().any(|e| matches!(
            e.payload,
            Command::LaunchSuperWeapon {
                target_rx: 18,
                target_ry: 18,
                ..
            }
        )));
        // Already in place: fire before dispersing, even if both are ready.
        arm(&mut sim, rival);
        let race = run(&sim, &mut guarded);
        assert!(race.iter().flatten().any(|e|
            matches!(e.payload, Command::LaunchSuperWeapon { .. })));
        assert!(!race.iter().flatten().any(|e| matches!(e.payload, Command::Scatter { .. })));
        sim.apply_house_order_groups(
            groups,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            !sim.super_weapons()
                .get(&owner)
                .unwrap()
                .get(&sw)
                .unwrap()
                .is_ready()
        );
        let before = available_money(sim.houses(), owner);
        let mut dispatched = 0;
        let mut peak = 0;
        for tick in 0..4000 {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
            if tick % 15 == 0 {
                let orders = run(&sim, &mut state);
                let sent = orders.iter().flatten().filter(|e| matches!(e.payload,
                    Command::MegaMission { mission: MissionType::Eaten, .. })).count();
                peak = peak.max(sent);
                dispatched += sent;
                sim.apply_house_order_groups(
                    orders,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                );
            }
        }
        assert!(peak > 1, "batch was serialized, peak {peak}");
        assert!(dispatched >= MIN_BATCH.min(count as usize), "sent {dispatched}");
        assert_eq!(available_money(sim.houses(), owner) - before, count * 250);
    }
}

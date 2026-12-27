//! Turn a cheap infantry batch into grinder income in a quiet, cash-poor base.
use super::*;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::sim::commander_state::{COLLECT_MUTANTS, MUTATION_TIMEOUT, STAGE_MUTATION};

type Cell = (u16, u16);
const CAPACITY: usize = 9 * 3;
const MIN_BATCH: usize = 5;

fn inside(c: Cell, p: Cell) -> bool {
    c.0.abs_diff(p.0) <= 1 && c.1.abs_diff(p.1) <= 1
}
fn slots(c: Cell) -> impl Iterator<Item = Cell> {
    (c.0.saturating_sub(1)..=c.0.saturating_add(1))
        .flat_map(move |x| (c.1.saturating_sub(1)..=c.1.saturating_add(1)).map(move |y| (x, y)))
}

// The stock receiver uses the death animation for InfDeath=9, whose
// MakeInfantry index selects the result. Other effects need their own model.
fn product(rules: &RuleSet) -> Option<&crate::rules::object_type::ObjectType> {
    if rules.ares_form() || rules.phobos() || rules.general.mutate_explosion {
        return None;
    }
    let death = rules.warhead(&rules.general.mutate_warhead)?.inf_death;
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

fn safe(view: &View, c: Cell) -> bool {
    !view.allies.iter().any(|u| inside(c, u.cell))
        && !view.contacts().any(|u| distance_sq(c, u.cell) <= 15 * 15)
}

fn clear(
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
    safe(view, c)
        && reaches(sim, zone, plant, 3)
        && !view
            .own
            .iter()
            .any(|u| inside(c, u.cell) && !eligible.contains(&u.id))
        && slots(c).all(|p| {
            reaches(sim, zone, p, 0)
                && !avoid.cell_has_ground_structure(p)
                && !bridges::deck_at(sim, p)
        })
}

fn pays(price: i32, refund: i32, clone: bool) -> bool {
    price > 0 && price < refund.saturating_mul(if clone { 2 } else { 1 })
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
        .find(|(_, o)| matches!(o.kind, STAGE_MUTATION | COLLECT_MUTANTS))
        .map(|(&id, &o)| (id, o));
    if let Some((id, _)) = old {
        state.orders.remove(&id);
    }
    let charge = converter(sim, rules, owner);
    if charge.is_none() && old.is_none() {
        return None;
    }
    let result = product(rules)?;
    let output = sim.interner().get(&result.id)?;
    let online = |u: &Own| {
        sim.entities()
            .get(u.id)
            .is_some_and(|e| e.building_online() && !e.in_construction_bstate())
    };
    let ty = |u: &Own| sim.interner().object_type(u.type_id, rules);
    let plant = view
        .own
        .iter()
        .filter(|u| {
            u.kind.building()
                && ty(u).is_some_and(|t| t.grinding && (!t.unit_absorb || t.infantry_absorb))
                && online(u)
        })
        .min_by_key(|u| {
            (
                old.is_none_or(|(id, _)| id != u.id),
                distance_sq(u.cell, view.base_center),
            )
        })?;
    let (id, home) = (plant.id, plant.cell);
    let frame = view.frame;
    if let Some((_, o)) = old.filter(|(_, o)| o.kind == COLLECT_MUTANTS) {
        if frame.saturating_sub(o.frame) > 900 {
            return None;
        }
        let center = decode_cell_key(o.target);
        state.orders.insert(id, o);
        for u in &mut view.own {
            if u.in_team || u.type_id != output || u.docked {
                continue;
            }
            let sent = state
                .orders
                .get(&u.id)
                .is_some_and(|l| l.kind == ENTER && l.target == id);
            if sent || (frame.saturating_sub(o.frame) <= 180 && inside(center, u.cell)) {
                if u.mission != Some(MissionType::Eaten) {
                    orders.send_mutant(state, u, id);
                }
                orders.hold(u.id);
                u.in_team = true;
            }
        }
        return None;
    }
    let (weapon, eta) = charge?;
    let money = crate::sim::credit_income::available_money(sim.houses(), owner);
    if money >= 3000
        || eta > 1200
        || matches!(
            state.strategy.approach,
            Approach::Defend | Approach::LastStand
        )
    {
        return None;
    }
    let started = old.map_or(frame, |(_, o)| o.frame);
    if frame.saturating_sub(started) >= MUTATION_TIMEOUT {
        return None;
    }
    let rival = sim
        .houses()
        .order()
        .iter()
        .copied()
        .filter(|&h| h != owner && !sim.house_alliances().is_allied(sim.interner(), owner, h))
        .filter_map(|h| converter(sim, rules, h).map(|r| r.1))
        .min();
    if rival.is_some_and(|e| e <= eta + 450) {
        if let Some((_, o)) = old {
            let c = decode_cell_key(o.target);
            for u in &mut view.own {
                if !u.in_team
                    && u.kind == Kind::Infantry
                    && (inside(c, u.cell)
                        || state.orders.get(&u.id).is_some_and(|l| {
                            l.kind == MOVE && inside(c, decode_cell_key(l.target))
                        }))
                {
                    orders.push([Command::Scatter { entity_id: u.id }]);
                    orders.hold(u.id);
                    u.in_team = true;
                }
            }
        }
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
    let clone = view
        .own
        .iter()
        .any(|u| u.kind.building() && ty(u).is_some_and(|t| t.cloning) && online(u));
    let usable = |p: &Profile| {
        p.kind == Kind::Infantry
            && !p.spy
            && !p.c4
            && !p.can_c4
            && !p.detect_disguise
            && !p.flies
            && !p.repairs
            && !p.no_manual_enter
    };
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
                && pays(cost, refund, clone)
                && roster.can_build(sim, rules, t))
            .then_some((index as i32, cost))
        })
        .min_by_key(|r| r.1);
    let mut group: Vec<_> = view
        .own
        .iter()
        .filter(|u| {
            !u.in_team
                && !u.on_bridge
                && !u.invulnerable
                && u.type_id != output
                && profiles.get(u.type_id).is_some_and(usable)
                && ty(u).is_some_and(|t| {
                    !t.not_human && !t.cyborg && pays(sim.cost_of(owner, t, rules), refund, clone)
                })
                && (bio_reactors::idle_at_home(view, state, u, 32)
                    || old.is_some_and(|(_, o)| {
                        u.mission == Some(MissionType::Move)
                            && state.orders.get(&u.id).is_some_and(|l| {
                                l.kind == MOVE
                                    && inside(decode_cell_key(o.target), decode_cell_key(l.target))
                            })
                    }))
        })
        .map(|u| u.id)
        .collect();
    let avoid = StructureAvoidance::new(sim, rules, view, profiles);
    let valid = |c| clear(sim, view, &avoid, c, home, &group);
    let center = old
        .map(|(_, o)| decode_cell_key(o.target))
        .filter(|&c| valid(c))
        .or_else(|| {
            (3u16..=10)
                .flat_map(|r| {
                    (home.0.saturating_sub(r)..=home.0.saturating_add(r)).flat_map(move |x| {
                        (home.1.saturating_sub(r)..=home.1.saturating_add(r)).filter_map(move |y| {
                            (x.abs_diff(home.0).max(y.abs_diff(home.1)) == r).then_some((x, y))
                        })
                    })
                })
                .find(|&c| valid(c))
        });
    if let Some(c) = center {
        group.retain(|&uid| {
            view.unit(uid)
                .and_then(|u| reach_of(sim, profiles, u))
                .is_some_and(|r| reaches(sim, r, c, 0))
        });
        group.sort_by_key(|&uid| view.unit(uid).map(|u| distance_sq(u.cell, c)));
    }
    let ready = eta == 0;
    let short = group.len() < MIN_BATCH;
    if ready
        && (center.is_none()
            || short
                && (recruit.is_none_or(|(_, cost)| money < cost)
                    || frame.saturating_sub(started) > 450))
    {
        let workers: Vec<_> = view
            .own
            .iter()
            .filter(|u| {
                !u.in_team
                    && !u.on_bridge
                    && ty(u).is_some_and(|t| t.slaved)
                    && distance_sq(u.cell, home) <= 32 * 32
            })
            .map(|u| u.cell)
            .collect();
        if let Some((_, c)) = workers
            .iter()
            .copied()
            .flat_map(slots)
            .map(|c| (workers.iter().filter(|&&p| inside(c, p)).count(), c))
            .filter(|&(n, c)| {
                n >= MIN_BATCH
                    && safe(view, c)
                    && ground_connected(sim, home, c)
                    && !view
                        .own
                        .iter()
                        .any(|u| u.kind == Kind::Infantry && inside(c, u.cell))
            })
            .max()
        {
            orders.launch_super_weapon(weapon, c);
            state.orders.insert(
                id,
                LastOrder {
                    kind: COLLECT_MUTANTS,
                    target: cell_key(c),
                    frame,
                },
            );
            return None;
        }
    }
    let c = center?;
    if short && recruit.is_none_or(|(_, cost)| cost > money) {
        return None;
    }
    let mut counts = [0usize; 9];
    let cells: Vec<_> = slots(c).collect();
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
    if ready
        && arrived >= MIN_BATCH
        && (arrived >= CAPACITY
            || frame.saturating_sub(started) >= 1050
            || (arrived == group.len() && recruit.is_none_or(|(_, cost)| cost > money)))
    {
        orders.launch_super_weapon(weapon, c);
        state.orders.insert(
            id,
            LastOrder {
                kind: COLLECT_MUTANTS,
                target: cell_key(c),
                frame,
            },
        );
        return None;
    }
    state.orders.insert(
        id,
        LastOrder {
            kind: STAGE_MUTATION,
            target: cell_key(c),
            frame: started,
        },
    );
    for u in &mut view.own {
        if !group.contains(&u.id) {
            continue;
        }
        if !inside(c, u.cell) {
            let Some(i) = (0..9)
                .filter(|&i| counts[i] < 3)
                .min_by_key(|&i| (counts[i], distance_sq(u.cell, cells[i])))
            else {
                continue;
            };
            counts[i] += 1;
            orders.move_to_exact(state, u, cells[i]);
        }
        orders.hold(u.id);
        u.in_team = true;
    }
    (group.len() < CAPACITY).then_some(recruit).flatten()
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
[Warheads]
0=CHANGE
[CHANGE]
InfDeath=9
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
Soylent=300
Speed=6
Strength=200
[WORK]
Slaved=yes
Speed=4
Strength=100
[BuildingTypes]
0=RECYCLE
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
        assert_eq!(slots((7, 8)).count() * 3, CAPACITY);
        rules.general.mutate_explosion = true;
        assert!(product(&rules).is_none());
    }
    #[test]
    fn converts_a_dense_batch_unless_rival_is_ready() {
        let rules = fixture();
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
        for (x, y) in slots((18, 18)) {
            sim.spawn_object("LINE", "Russians", x, y, 0, &rules)
                .unwrap();
        }
        let profiles = Profiles::new(sim.interner(), &rules);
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
        let mut staging = ArmyState::default();
        assert!(
            run(&sim, &mut staging)
                .iter()
                .flatten()
                .any(|e| matches!(e.payload, Command::Move { .. }))
        );
        assert_eq!(staging.orders[&plant].kind, STAGE_MUTATION);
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
        // A second ready converter makes the assembled troops scatter.
        arm(&mut sim, rival);
        let evasion = run(&sim, &mut guarded);
        assert!(
            evasion
                .iter()
                .flatten()
                .any(|e| matches!(e.payload, Command::Scatter { .. }))
        );
        assert!(
            !evasion
                .iter()
                .flatten()
                .any(|e| matches!(e.payload, Command::LaunchSuperWeapon { .. }))
        );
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
        for tick in 0..700 {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
            if tick % 15 == 0 {
                let orders = run(&sim, &mut state);
                dispatched += orders.iter().flatten().count();
                sim.apply_house_order_groups(
                    orders,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                );
            }
        }
        assert!(dispatched >= MIN_BATCH, "sent {dispatched}");
        assert_eq!(available_money(sim.houses(), owner) - before, 9 * 300);
    }
}

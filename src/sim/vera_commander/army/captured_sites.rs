//! Sell confirmed enemy captures when the normal sale is legal.
//! An engineer transfer is recorded when it happens. Mind control
//! must still be in effect when the decision is made.
use super::*;
use crate::sim::commander_bridge::sustains_base;
use crate::sim::production::can_sell_building;

pub(in crate::sim::vera_commander) fn sell_captures(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    enabled: bool,
) {
    if !enabled
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_FORCES
                | vera20k_wasm_ext_abi::DOMAIN_PRODUCTION
                | vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
        )
    {
        state.pending_sales.clear();
        return;
    }
    let eligible = |b: &Own| {
        b.kind.building()
            && b.hp > 0
            && b.mission != Some(MissionType::Selling)
            && profiles
                .get(b.type_id)
                .is_some_and(|p| !p.capturable_tech && !p.bridge_hut && p.tech_site.is_none())
            && sim
                .interner()
                .object_type_in_category(
                    b.type_id,
                    crate::rules::object_type::ObjectCategory::Building,
                    rules,
                )
                .is_some_and(|ty| !ty.unsellable && !ty.needs_engineer)
            && sim.entities().get_if_object_alive(b.id).is_some_and(|e| {
                e.owner() == view.owner
                    && view.enemies.contains(&e.initial_owner())
                    && e.building.has_been_captured.is_set()
            })
    };
    state.pending_sales.retain(|&id, _| {
        view.unit(id).is_some_and(eligible)
            && sim.entities().get_if_object_alive(id).is_some_and(|e| {
                !e.seldom.mind_control.is_mind_controlled()
                    && e.seldom.capture_infantry_type_index.get() >= 0
            })
    });
    // Only the current controller's own link to this building counts.
    // A freed building or a stale control node cannot authorize a sale.
    for b in view.own.iter().filter(|b| b.kind.building()) {
        let id = b.id;
        if !state.pending_sales.contains_key(&id) {
            let Some(controller) = sim
                .entities()
                .get_if_object_alive(id)
                .and_then(|e| e.seldom.mind_control.controller())
            else {
                continue;
            };
            let enemy = sim
                .entities()
                .get_if_object_alive(controller)
                .filter(|e| e.owner() == view.owner)
                .and_then(|e| e.capture_manager())
                .and_then(|manager| manager.original_owner(id))
                .is_some_and(|house| view.enemies.contains(&house));
            if !enemy || !eligible(b) {
                continue;
            }
        }
        offer_sale(sim, rules, view, state, orders, id);
    }
}

fn offer_sale(
    sim: &Simulation, rules: &RuleSet, view: &View,
    state: &mut ArmyState, orders: &mut Orders<'_>, id: u64,
) {
    let scheduled = |site| {
        orders.groups().iter().flatten().any(
            |e| matches!(e.payload, Command::SellBuilding { entity_id } if entity_id == site),
        )
    };
    if !can_sell_building(sim, rules, id) || scheduled(id) {
        return;
    }
    // Keep a building that actually counts for Short Game. A sale
    // issued earlier this turn won't show up in the mission yet.
    if sim.session().game_options().short_game
        && sustains_base(sim, rules, id)
        && !view.own.iter().any(|other| {
            other.id != id
                && other.kind.building()
                && other.hp > 0
                && other.mission != Some(MissionType::Selling)
                && sustains_base(sim, rules, other.id)
                && !scheduled(other.id)
        })
    {
        return;
    }
    orders.push([Command::SellBuilding { entity_id: id }]);
    state.strategy.expecting_refund = true;
}

// Only committed, in-range attackers count. The placement survey also uses
// remembered contacts, which cannot establish that a sale is necessary.
pub(in crate::sim::vera_commander) fn sell_under_fire(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let mut incoming = BTreeMap::<u64, i64>::new();
    for e in view.contacts() {
        let Some(crate::sim::combat::TargetKind::Entity(id)) = sim.entities().attack_target_of(e.id) else {
            continue;
        };
        let Some(b) = view.unit(id) else { continue };
        if !b.kind.building()
            || b.invulnerable
            || b.hp <= 0
            || b.mission == Some(MissionType::Selling)
        {
            continue;
        }
        if !sim.entities().get_with_status(e.id).is_some_and(|(_, status)|
                status.is_object_alive() && !status.in_limbo() && !status.is_offline())
        {
            continue;
        }
        if let Some(damage) = crate::sim::commander_bridge::next_site_hit(sim, rules, e.id, id) {
            *incoming.entry(id).or_default() += i64::from(damage.max(0));
        }
    }
    for (id, damage) in incoming {
        if view.unit(id).is_some_and(|b| damage >= i64::from(b.hp)) {
            offer_sale(sim, rules, view, state, orders, id);
        }
    }
}

/// Evacuation and ordinary sales are planned independently. Resolve the
/// last remaining conflict after both batches have been assembled.
pub(in crate::sim::vera_commander) fn retain_base(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    groups: &mut Vec<Vec<crate::sim::command::CommandEnvelope>>,
) {
    if !sim.session().game_options().short_game {
        return;
    }
    let sold: BTreeSet<_> = groups
        .iter()
        .flatten()
        .filter_map(|e| match e.payload {
            Command::SellBuilding { entity_id } => Some(entity_id),
            _ => None,
        })
        .collect();
    if sold.is_empty() {
        return;
    }
    let mut keep = None;
    for b in view.own.iter().filter(|u| {
        u.kind.building()
            && u.hp > 0
            && u.mission != Some(MissionType::Selling)
            && sustains_base(sim, rules, u.id)
    }) {
        if !sold.contains(&b.id) {
            return;
        }
        keep = keep.max(Some((b.hp, b.id)));
    }
    if let Some((_, id)) = keep {
        for group in groups.iter_mut() {
            group
                .retain(|e| !matches!(e.payload,Command::SellBuilding{entity_id} if entity_id==id));
        }
        groups.retain(|g| !g.is_empty());
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_legal_sale_needs_lethal_fire_on_the_actual_site() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let mut rules = RuleSet::from_ini(&clear_ground_ini("[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=SHOP\n[SHOP]\nStrength=1000\nCost=1100\nFactory=UnitType\n[VehicleTypes]\n0=RAIDER\n[RAIDER]\nStrength=300\nSpeed=6\nPrimary=Gun\n[Gun]\nDamage=100\nROF=100\nRange=8\nProjectile=Shell\nWarhead=AP\n[Projectiles]\n0=Shell\n[Shell]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n")).unwrap();
    rules.set_buildup_control_for_test("SHOP", [0, 17, 3]);
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    let id = sim
        .spawn_object("SHOP", "Americans", 20, 20, 0, &rules)
        .unwrap();
    let shooter = sim
        .spawn_object("RAIDER", "Russians", 25, 20, 0, &rules)
        .unwrap();
    let mut v = huts_view(
        300,
        vec![Own {
            type_id: sim.interner().get("SHOP").unwrap(),
            kind: Kind::Building,
            hp: 80,
            ..engineer_at(id, (20, 20))
        }],
        vec![],
    );
    v.owner = sim.interner().get("Americans").unwrap();
    v.seen.push(Seen {
        id: shooter,
        type_id: sim.interner().get("RAIDER").unwrap(),
        kind: Kind::Vehicle,
        owner: sim.interner().get("Russians").unwrap(),
        cell: (25, 20),
        hp: 300,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let sold = |sim: &Simulation, v: &View| {
        let mut orders = Orders::new(v.owner, 300, 300);
        let mut state = ArmyState::default();
        sell_under_fire(sim, &rules, v, &mut state, &mut orders);
        orders
            .groups()
            .iter()
            .flatten()
            .any(|e| matches!(e.payload,Command::SellBuilding{entity_id} if entity_id==id))
    };
    assert!(!sold(&sim, &v));
    assert!(crate::sim::combat::install_entity_attack_target_for_test(
        sim.entities_mut_for_test(),
        shooter,
        id
    ));
    assert!(!sold(&sim, &v), "keep the last short-game structure");
    let second = sim.spawn_object("SHOP", "Americans", 34, 20, 0, &rules).unwrap();
    v.own.push(Own { id: second, cell:(34,20), ..v.own[0].clone() });
    assert!(sold(&sim, &v));
    v.own[0].invulnerable = true;
    assert!(!sold(&sim, &v));
    v.own[0].invulnerable = false;
    v.own[0].hp = 240;
    assert!(!sold(&sim, &v));
    v.own[0].hp = 80;
    let mut batch = Orders::new(v.owner, 300, 300);
    batch.push([Command::SellBuilding { entity_id: id }, Command::SellBuilding { entity_id: second }]);
    let mut groups = batch.into_groups();
    retain_base(&sim, &rules, &v, &mut groups);
    assert_eq!(groups.iter().flatten().count(), 1);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn sell_a_controlled_or_engineered_enemy_factory_but_keep_tech_and_returned_property() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::capture_manager::CaptureManagerState;
    use crate::sim::world::FrameEffects;
    let mut rules=RuleSet::from_ini(&clear_ground_ini("[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=SHOP\n1=POST\n2=LOCKED\n[SHOP]\nStrength=800\nCost=1100\nFactory=UnitType\nCapturable=yes\n[POST]\nStrength=200\nCapturable=yes\nNeedsEngineer=yes\n[LOCKED]\nStrength=300\nUnsellable=yes\n[InfantryTypes]\n0=HANDLER\n[HANDLER]\nStrength=90\n")).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    let p = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let mut own = Vec::new();
    for (i, name) in ["SHOP", "SHOP", "SHOP", "POST", "LOCKED", "HANDLER"]
        .iter()
        .enumerate()
    {
        let x = 10 + i as u16 * 6;
        let initial = if i == 2 || i == 5 {
            "Americans"
        } else {
            "Russians"
        };
        let id = sim.spawn_object(name, initial, x, 20, 0, &rules).unwrap();
        if i == 2 {
            sim.change_owner_with_rules(id, enemy, &rules, None, &mut FrameEffects::default());
        }
        if i != 5 {
            sim.change_owner_with_rules(id, owner, &rules, None, &mut FrameEffects::default());
        }
        own.push(Own {
            type_id: sim.interner().get(name).unwrap(),
            hp: 100,
            kind: if i == 5 {
                Kind::Infantry
            } else {
                Kind::Building
            },
            ..engineer_at(id, (x, 20))
        });
    }
    let [controlled, engineered, returned, post, locked, handler] =
        std::array::from_fn(|i| own[i].id);
    sim.entity_mut_for_test(handler)
        .unwrap()
        .set_capture_manager_for_test(Box::new(CaptureManagerState::with_nodes_for_test(&[
            (controlled, enemy),
            (post, enemy),
            (locked, enemy),
        ])));
    for id in [controlled, post, locked] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .seldom
            .mind_control
            .capture(handler, 0);
    }
    for id in [engineered, returned] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .seldom
            .capture_infantry_type_index
            .record(0);
    }
    let mut v = huts_view(300, own, vec![]);
    v.owner = owner;
    v.enemies = vec![enemy];
    let mut state = ArmyState::default();
    state.note_engineer_capture(engineered, handler, 0, 290);
    state.pending_sales.insert(returned, 290);
    let mut o = Orders::new(owner, 0, 300);
    sell_captures(&sim, &rules, &v, &p, &mut state, &mut o, true);
    assert!(o.groups().is_empty());
    assert_eq!(
        state.pending_sales.keys().copied().collect::<Vec<_>>(),
        [engineered]
    );

    rules.set_buildup_control_for_test("SHOP", [0, 17, 3]);
    rules.set_buildup_control_for_test("POST", [0, 17, 3]);
    v.frame += 1200;
    let mut o = Orders::new(owner, 1, v.frame);
    for _ in 0..2 {
        sell_captures(&sim, &rules, &v, &p, &mut state, &mut o, true);
    }
    let sold: Vec<_> = o
        .groups()
        .iter()
        .flatten()
        .map(|e| match e.payload {
            Command::SellBuilding { entity_id } => entity_id,
            _ => panic!("unexpected order"),
        })
        .collect();
    assert_eq!(sold, [controlled, engineered]);
    assert!(state.strategy.expecting_refund);

    // A node alone is insufficient once control ends. The order for a
    // captured building must also disappear once it leaves the house.
    sim.entity_mut_for_test(controlled)
        .unwrap()
        .seldom
        .mind_control
        .set_controller_for_test(None);
    v.own.retain(|u| u.id != engineered);
    let mut after = Orders::new(owner, 2, v.frame + 60);
    sell_captures(&sim, &rules, &v, &p, &mut state, &mut after, true);
    assert!(after.groups().is_empty() && state.pending_sales.is_empty());
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn short_game_keeps_a_counted_capture_while_other_sales_finish() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::world::FrameEffects;
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=PLANT\n1=DECOY\n\
         [PLANT]\nStrength=800\nCost=1100\nCapturable=yes\n\
         [DECOY]\nStrength=400\nDontScore=yes\n",
    ))
    .unwrap();
    rules.set_buildup_control_for_test("PLANT", [0, 17, 3]);
    let mut sim = rival_arena_with_size(&rules, 17, 48);
    sim.intern_rule_type_ids(&rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = true;
    let p = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let mut state = ArmyState::default();
    let mut own = Vec::new();
    for (i, name) in ["PLANT", "PLANT", "DECOY"].iter().enumerate() {
        let x = 10 + i as u16 * 6;
        let id = sim
            .spawn_object(name, "Russians", x, 20, 0, &rules)
            .unwrap();
        sim.change_owner_with_rules(id, owner, &rules, None, &mut FrameEffects::default());
        assert_eq!(sustains_base(&sim, &rules, id), i < 2);
        if i < 2 {
            sim.entity_mut_for_test(id)
                .unwrap()
                .seldom
                .capture_infantry_type_index
                .record(0);
            state.note_engineer_capture(id, 100 + i as u64, 0, 290);
            assert!(can_sell_building(&sim, &rules, id));
        }
        own.push(Own {
            type_id: sim.interner().get(name).unwrap(),
            hp: 100,
            kind: Kind::Building,
            ..engineer_at(id, (x, 20))
        });
    }
    let first = own[0].id;
    let second = own[1].id;
    let mut v = huts_view(300, own, vec![]);
    v.owner = owner;
    v.enemies = vec![enemy];
    let sales = |view: &View, mut orders: Orders<'_>| {
        let mut deciding = state.clone();
        sell_captures(&sim, &rules, view, &p, &mut deciding, &mut orders, true);
        orders
            .groups()
            .iter()
            .flatten()
            .filter_map(|e| match e.payload {
                Command::SellBuilding { entity_id } => Some(entity_id),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(sales(&v, Orders::new(owner, 0, 300)), [first]);
    let mut queued = Orders::new(owner, 1, 301);
    queued.push([Command::SellBuilding { entity_id: second }]);
    assert_eq!(sales(&v, queued), [second]);
    v.own[0].mission = Some(MissionType::Selling);
    assert!(sales(&v, Orders::new(owner, 2, 302)).is_empty());
}

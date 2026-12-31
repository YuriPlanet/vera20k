use super::*;
#[cfg(test)]
use crate::map::entities::EntityCategory;
// Run before the fleet claims the ships it will send into combat.
// A naval battle need not coincide with a land advance.
pub(in crate::sim::vera_commander::army) fn shield_fleet(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    naval: &[&Own],
) -> bool {
    if !sim.session().game_options().super_weapons
        || module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
        )
    {
        return false;
    }
    let Some((power, _)) = find_ready_super(sim, rules, view.owner, SuperWeaponKind::IronCurtain) else {
        return false;
    };
    let crew: Vec<_> = naval
        .iter()
        .copied()
        .filter(|s| {
            !s.docked
                && !s.in_team
                && !s.invulnerable
                && !orders.held(s.id)
                && s.mission != Some(MissionType::Enter)
                && profiles
                    .get(s.type_id)
                    .is_some_and(|p| !p.organic && p.hits_ships && p.speed > 0 && p.ground_range > 0)
        })
        .collect();
    let killable = |e: &Seen| {
        if e.kind != Kind::Naval || e.invulnerable || !profiles.get(e.type_id).is_some_and(|p| p.organic) {
            return false;
        }
        let Some(ty) = sim.interner().object_type(e.type_id, rules) else { return false };
        !rules.phobos()
            || ty
                .phobos_invulnerability
                .iron_curtain
                .effect_on_organics
                .unwrap_or(rules.invulnerability_globals().iron_curtain.effect_on_organics)
                == crate::rules::invulnerability_rules::IronCurtainEffect::Kill
    };
    // The stock effect delivers the type's strength as a C4 hit.
    // Armor bonuses can leave even an organic target alive.
    let lethal = |e: &Seen| {
        if !killable(e) {
            return false;
        }
        if rules.phobos() {
            return true;
        } // Kill bypasses defenses.
        let Some(p) = profiles.get(e.type_id) else { return false };
        let Some(verses) =
            rules.warhead(&rules.bridge_warheads.c4_name).and_then(|w| w.verses_f64.get(p.armor))
        else {
            return false;
        };
        let mut damage = f64::from(p.hp) * *verses;
        if let Some(target) = sim.entities().get(e.id) {
            let d = crate::sim::combat::receiver_divisors(
                target,
                sim.interner().object_type(e.type_id, rules),
                rules,
                sim.interner(),
                sim.houses(),
                target.phobos_armor_multiplier(),
            );
            damage /= f64::from_bits(d.unit_armor.bits())
                * f64::from(f32::from_bits(d.house_type_armor.bits()))
                * d.ae_armor
                * d.rank_armor.map_or(1.0, |v| f64::from_bits(v.bits()));
        }
        damage.floor() >= f64::from(e.hp)
    };
    let safe = |at| {
        !friendly_infantry_in_3x3(view, profiles, at)
            && !view.contacts().any(|e| {
                if e.kind.building() {
                    building_overlaps_3x3(sim, rules, e.cell, e.type_id, at)
                } else {
                    grid::inside(e.cell, at) && e.kind != Kind::Infantry && !killable(e)
                }
            })
    };
    let mut best = None;
    let mut group = Vec::new();
    for &s in &crew {
        let Some(ship) = profiles.get(s.type_id) else { continue };
        let Some(enemy) = view
            .contacts()
            .filter(|e| {
                e.kind == Kind::Naval
                    && !e.invulnerable
                    && profiles.get(e.type_id).is_some_and(|p| ship.rate_vs(p) > 0)
                    && distance_sq(e.cell, s.cell) <= (ship.ground_range + 8).clamp(9, 24).pow(2)
            })
            .min_by_key(|e| (distance_sq(s.cell, e.cell), e.id))
        else {
            continue;
        };
        group.push(s);
        for x in s.cell.0.saturating_sub(1)..=s.cell.0.saturating_add(1) {
            for y in s.cell.1.saturating_sub(1)..=s.cell.1.saturating_add(1) {
                let at = (x, y);
                let mut count = 0;
                let mut value = 0i64;
                for u in &crew {
                    if grid::inside(u.cell, at)
                        && let Some(p) = profiles.get(u.type_id)
                        && profiles.get(enemy.type_id).is_some_and(|other| p.rate_vs(other) > 0)
                    {
                        count += 1;
                        value += i64::from(p.cost);
                    }
                }
                if count < MIN_IC_PUSH_UNITS || value < MIN_CLUSTER_VALUE || !safe(at) {
                    continue;
                }
                let score = (
                    value,
                    count,
                    std::cmp::Reverse(distance_sq(s.cell, enemy.cell)),
                    std::cmp::Reverse(at),
                    std::cmp::Reverse(enemy.id),
                );
                best = Some(best.map_or(score, |old| std::cmp::max(old, score)));
            }
        }
    }
    // Assemble outside gun range. Do not delay an already engaged squad
    // to fill the last few slots.
    let under_fire = group.iter().any(|s| {
        view.contacts().any(|e| {
            profiles.get(e.type_id).is_some_and(|p| {
                profiles.get(s.type_id).is_some_and(|q| p.rate_vs(q) > 0)
                    && distance_sq(s.cell, e.cell) <= p.ground_range.clamp(1, 64).pow(2)
            })
        })
    });
    if !under_fire
        && group.len() >= 3
        && best.is_none_or(|(_, n, ..)| n < group.len().min(9))
        && grid::gather(sim, view, profiles, state, orders, &group, false)
    {
        return true;
    }
    if let Some((_, _, _, std::cmp::Reverse(at), std::cmp::Reverse(id))) = best
        && let Some(enemy) = view.contact(id)
    {
        orders.launch_super_weapon(power, at);
        let push: Vec<_> = crew
            .into_iter()
            .filter(|u| {
                grid::inside(u.cell, at)
                    && profiles
                        .get(u.type_id)
                        .zip(profiles.get(enemy.type_id))
                        .is_some_and(|(p, q)| p.rate_vs(q) > 0)
            })
            .collect();
        orders.attack(state, &push, enemy);
        for u in push {
            orders.hold(u.id);
        }
        return true;
    }
    // An attached parasite is off the map. Shield the host to force a
    // release. Only a visible organic target can be struck directly.
    let rescue = view
        .army()
        .filter(|s| {
            s.kind == Kind::Naval
                && !s.invulnerable
                && !s.docked
                && sim.entities().get(s.id).is_some_and(|e| e.parasite().eater().is_some())
                && profiles
                    .get(s.type_id)
                    .is_some_and(|p| !p.organic && p.cost >= MIN_CLUSTER_VALUE as i32 / 2)
                && safe(s.cell)
        })
        .max_by_key(|s| (profiles.get(s.type_id).map(|p| p.cost), std::cmp::Reverse(s.id)));
    if let Some(s) = rescue {
        orders.launch_super_weapon(power, s.cell);
        return true;
    }
    let prey = view
        .contacts()
        .filter(|e| lethal(e) && safe(e.cell))
        .filter_map(|e| {
            let threat = profiles.get(e.type_id)?;
            // A naval grab can also cull a wounded victim. The land
            // parasite role deliberately excludes that combination.
            let grip = sim.interner().object_type(e.type_id, rules).is_some_and(|ty| {
                (0..ty.weapon_count.clamp(2, 32)).any(|slot| {
                    ty.weapon_at(slot as usize)
                        .and_then(|key| rules.weapon(key))
                        .and_then(|w| rules.weapon_warhead(w))
                        .is_some_and(|wh| wh.parasite)
                })
            });
            let dangerous = grip
                && view.army().any(|s| {
                    s.kind == Kind::Naval
                        && distance_sq(s.cell, e.cell) <= 8 * 8
                        && profiles.get(s.type_id).is_some_and(|p| !p.organic && p.cost >= threat.cost)
                });
            let value: i64 = view
                .contacts()
                .filter(|q| grid::inside(q.cell, e.cell) && lethal(q))
                .filter_map(|q| profiles.get(q.type_id).map(|p| p.value(q.hp)))
                .sum();
            (dangerous || value >= MIN_CLUSTER_VALUE).then_some((value, std::cmp::Reverse(e.id), e.cell))
        })
        .max();
    if let Some((_, _, at)) = prey {
        orders.launch_super_weapon(power, at);
        return true;
    }
    false
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn shields_ships_without_a_land_wave_and_only_strikes_hostile_organics() {
    use super::super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        64,
        (20..46).flat_map(|x| (20..46).map(move |y| (x, y))),
    );
    sim.session_mut_for_test().game_options_mut_for_test().super_weapons = true;
    let owner = sim.interner().get("Russians").unwrap();
    let power = sim.interner().get("IronCurtainSpecial").unwrap();
    let mut inst = crate::sim::superweapon::SuperWeaponInstance::new(power, owner, 0);
    inst.set_is_active_for_test(true);
    inst.set_is_ready_for_test(true);
    crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, owner, power, inst);
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |s| sim.interner().get(s).unwrap();
    let units: Vec<_> = (0..3)
        .map(|i| Own {
            type_id: key("SUB"),
            kind: Kind::Naval,
            category: EntityCategory::Unit,
            hp: 600,
            mission: Some(MissionType::Guard),
            ..engineer_at(2 + i, (27 + i as u16, 30))
        })
        .collect();
    let mut view = huts_view(90, units, vec![]);
    view.owner = key("Russians");
    view.seen.push(Seen {
        id: 12,
        type_id: key("BSUB"),
        kind: Kind::Naval,
        cell: (34, 30),
        owner: key("Americans"),
        hp: 900,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let cast = |v: &View| {
        let mut o = Orders::new(v.owner, 90, 90);
        shield_fleet(
            &sim,
            rules,
            v,
            &profiles,
            &mut ArmyState::default(),
            &mut o,
            &v.own.iter().collect::<Vec<_>>(),
        );
        o.into_groups().into_iter().flatten().find_map(|c| {
            if let Command::LaunchSuperWeapon { target_rx, target_ry, .. } = c.payload {
                Some((target_rx, target_ry))
            } else {
                None
            }
        })
    };
    let cell = cast(&view).unwrap();
    assert!(view.own.iter().all(|s| grid::inside(s.cell, cell)));
    view.own.truncate(1);
    assert_eq!(cast(&view), None);
    view.seen[0].type_id = key("SQD");
    view.seen[0].cell = (31, 30);
    view.seen[0].hp = 200;
    view.own[0].type_id = key("DRED");
    assert_eq!(cast(&view), Some((31, 30)));
    view.seen[0].hp += 1;
    assert_eq!(cast(&view), None);
    view.seen[0].hp -= 1;
    view.own.push(Own {
        type_id: key("SQD"),
        kind: Kind::Naval,
        category: EntityCategory::Unit,
        ..engineer_at(16, (31, 31))
    });
    assert_eq!(cast(&view), None);
}

//! Respond to witnessed disembarkations between strategic decisions.
//! Only nearby guns that can fire now may switch off the carrier.
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::mission_data::MissionType;
use crate::sim::combat::{TargetKind, fire_error::FireError};
use crate::sim::command::Command;
use crate::sim::mission::MissionId;

pub(super) const WINDOW: u32 = 45;

pub(super) fn respond(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let groups = orders(sim, rules);
    !groups.is_empty() && sim.apply_house_order_groups(groups, rules, effects)
}

fn orders(sim: &Simulation, rules: &RuleSet) -> Vec<Vec<CommandEnvelope>> {
    let frame = sim.session().battle_frame();
    let entities = sim.entities();
    let mut groups = Vec::new();
    for &owner in sim.houses().order() {
        let Some(house) = sim.houses().get(&owner) else {
            continue;
        };
        let Some(brain) = house.vera_commander() else {
            continue;
        };
        if brain.army.observed_drops.is_empty()
            || !house.plays_commander()
            || house.is_defeated()
            || !house
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|t| t.next_gen && t.guard)
            || module_claims(
                sim.houses(),
                sim.ext_modules(),
                owner,
                vera20k_wasm_ext_abi::DOMAIN_FORCES,
            )
        {
            continue;
        }
        let targets: Vec<_> = brain
            .army
            .observed_drops
            .iter()
            .filter_map(|(&id, &seen)| {
                let (u, status) = entities.get_with_status(id)?;
                if frame.saturating_sub(seen) > WINDOW
                    || status.in_limbo()
                    || status.is_dying()
                    || !status.is_object_alive()
                    || owner == u.owner()
                    || sim
                        .house_alliances()
                        .is_allied(sim.interner(), owner, u.owner())
                {
                    return None;
                }
                let ty = sim.interner().object_type(u.type_ref(), rules)?;
                (ty.engineer || (ty.agent && ty.infiltrate)).then_some((id, u))
            })
            .collect();
        if targets.is_empty() {
            continue;
        }
        let mut group = Vec::new();
        for slot in entities.live_slots() {
            if slot.owner() != owner
                || !matches!(
                    slot.category(),
                    EntityCategory::Infantry | EntityCategory::Structure
                )
                || !slot.hot().is_alive()
                || slot.status().in_limbo()
                || slot.status().is_dying()
                || crate::sim::commander_bridge::in_team(sim, slot.id())
            {
                continue;
            }
            let mission = slot.hot().mission();
            let available = |m: MissionId| {
                matches!(
                    m.known(),
                    Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Attack)
                )
            };
            if !available(mission.effective())
                || (mission.queued() != MissionId::NONE && !available(mission.queued()))
            {
                continue;
            }
            let Some(actor) = slot.entity() else { continue };
            let here = (actor.position.rx(), actor.position.ry());
            let current = entities.attack_target_of(slot.id());
            if targets
                .iter()
                .any(|&(id, _)| current == Some(TargetKind::Entity(id)))
            {
                continue;
            }
            let Some((_, target_id)) = targets
                .iter()
                .filter_map(|&(id, u)| {
                    let d = model::distance_sq(here, (u.position.rx(), u.position.ry()));
                    (d <= 100
                        && matches!(
                            sim.selected_weapon_fire_error(
                                rules,
                                slot.id(),
                                TargetKind::Entity(id),
                                true,
                            ),
                            FireError::Ok | FireError::Facing | FireError::Rotating
                        ))
                    .then_some((d, id))
                })
                .min()
            else {
                continue;
            };
            let Some(ty) = sim.interner().object_type(actor.type_ref(), rules) else {
                continue;
            };
            if crate::sim::combat::combat_weapon::weapon_damage_value(
                actor,
                ty,
                entities,
                rules,
                sim.interner(),
            ) <= 0
            {
                continue;
            }
            group.push(CommandEnvelope::new(
                owner,
                sim.session().tick(),
                Command::Attack {
                    attacker_id: slot.id(),
                    target_id,
                },
            ));
        }
        if !group.is_empty() {
            groups.push(group);
        }
    }
    groups
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;

    #[test]
    fn only_a_witnessed_hostile_drop_changes_targets() {
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
        else {
            return;
        };
        let rules = &retail.rules;
        for (profile, name, near, react) in [
            (AiProfile::Adaptive, "SPY", true, true),
            (AiProfile::Adaptive, "ENGINEER", true, true),
            (AiProfile::Adaptive, "SPY", false, false),
            (AiProfile::Adaptive, "E1", true, false),
            (AiProfile::Original, "SPY", true, false),
            (AiProfile::Vera, "SPY", true, false),
        ] {
            let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
            sim.run_commanders_idle_for_test();
            sim.intern_rule_type_ids(rules);
            sim.resolve_type_handles(rules);
            let owner = sim.interner().get("Russians").unwrap();
            *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
            let h = sim.houses_mut_for_test().get_mut(&owner).unwrap();
            h.set_difficulty_for_test(HouseDifficulty::Hard);
            h.play_ai_profile(profile, rules, 0, 0);
            let car = sim
                .spawn_object("FV", "Americans", 16, 16, 64, rules)
                .unwrap();
            let p = sim
                .spawn_object(name, "Americans", 17, 16, 64, rules)
                .unwrap();
            let advance = |s: &mut Simulation| {
                s.advance_tick(&[], Some(rules), None, None, 67);
            };
            assert!(sim.apply_command(
                "Americans",
                &Command::clicked_mission(p, MissionType::Enter, TargetKind::Entity(car)),
                Some(rules)
            ));
            for _ in 0..120 {
                advance(&mut sim);
                if sim.entities().in_limbo(p) {
                    break;
                }
            }
            assert!(sim.entities().in_limbo(p), "{name} did not board");
            if near {
                sim.spawn_object("NACNST", "Russians", 12, 15, 64, rules)
                    .unwrap();
            }
            let gun = if near {
                sim.spawn_object("NAFLAK", "Russians", 17, 18, 64, rules)
                    .unwrap()
            } else {
                0
            };
            let guard = sim
                .spawn_object("E2", "Russians", 16, 18, 64, rules)
                .unwrap();
            if name == "SPY" {
                let uniform = sim.entities().get(guard).unwrap().type_ref();
                sim.entity_mut_for_test(p)
                    .unwrap()
                    .disguise_mut_for_test()
                    .acquire(0, Some(uniform), Some(owner));
            }
            assert!(orders(&sim, rules).is_empty());
            assert!(sim.apply_command(
                "Russians",
                &Command::Attack {
                    attacker_id: guard,
                    target_id: car
                },
                Some(rules)
            ));
            assert!(sim.apply_command(
                "Americans",
                &Command::UnloadPassengers { transport_id: car },
                Some(rules)
            ));
            for _ in 0..120 {
                advance(&mut sim);
                if !sim.entities().in_limbo(p) {
                    break;
                }
            }
            assert!(!sim.entities().in_limbo(p), "{name} did not exit");
            if name == "SPY" {
                assert!(sim.entities().get(p).unwrap().active_disguise().is_some());
            }
            let observed = sim.houses()[&owner]
                .vera_commander()
                .is_some_and(|s| s.army.observed_drops.contains_key(&p));
            assert_eq!(observed, react, "{name}, near={near}, {profile:?}");
            if !react {
                assert!(orders(&sim, rules).is_empty());
                continue;
            }
            let initial = sim.entities().health(p).unwrap().current();
            let mut fired = false;
            for _ in 0..45 {
                for cmd in orders(&sim, rules).into_iter().flatten() {
                    assert!(
                        matches!(cmd.payload,Command::Attack{attacker_id,target_id} if attacker_id==guard && attacker_id!=gun && target_id==p)
                    );
                    assert!(sim.apply_command("Russians", &cmd.payload, Some(rules)));
                }
                fired |= sim.entities().attack_target_of(guard) == Some(TargetKind::Entity(p));
                advance(&mut sim);
            }
            assert!(fired, "{name} never targeted");
            assert!(
                sim.entities()
                    .health(p)
                    .is_none_or(|h| h.current() < initial),
                "{name} took no damage"
            );
            assert!(orders(&sim, rules).is_empty());
        }
    }
}

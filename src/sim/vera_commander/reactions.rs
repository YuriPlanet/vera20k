//! Short reactions between strategic decisions share the same command clock.
//! A bomber can recover its building target after automatic retaliation.
//! A firing Mirage can be clicked between two strategic thinks. Sample once
//! per four frames, or on LAN command boundaries. Only the first sample
//! after a shot can react, and only if the blink is still active. Never
//! add this contact to the survey or memory.
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::mission_data::MissionType;
use crate::rules::vera_ai::AiProfile;
use crate::sim::cloak_disguise::VisualCharacterQuery;
use crate::sim::combat::{TargetKind, fire_error::FireError};
use crate::sim::command::Command;
use crate::sim::mission::MissionId;

const PERIOD: u32 = 4;
const LOCAL_CELLS: i32 = 8;

// The commander is skipped between LAN sends. A second four-frame
// filter there would meet a five-frame send only every twentieth frame.
fn sample_period(send_rate: u32) -> u32 {
    if send_rate > 1 { send_rate } else { PERIOD }
}

fn first_sample(frame: u32, start: i32, remaining: i32, period: u32) -> bool {
    remaining > 0 && (1..=period).contains(&frame.wrapping_sub(start as u32))
}

pub(super) fn respond(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let groups = orders(sim, rules);
    !groups.is_empty() && sim.apply_house_order_groups(groups, rules, effects)
}

fn orders(sim: &Simulation, rules: &RuleSet) -> Vec<Vec<CommandEnvelope>> {
    let frame = sim.session().binary_frame();
    let period = sample_period(
        sim.session()
            .network_command_timing()
            .map_or(1, |timing| u32::from(timing.frame_send_rate().get())),
    );
    if !frame.is_multiple_of(period) {
        return Vec::new();
    }
    let eligible = |owner| {
        sim.houses().get(&owner).is_some_and(|h| {
            h.ai_profile() == AiProfile::Adaptive
                && h.plays_commander()
                && !h.is_defeated()
                && !module_claims(
                    sim.houses(),
                    sim.ext_modules(),
                    owner,
                    vera20k_wasm_ext_abi::DOMAIN_FORCES,
                )
        })
    };
    if !sim.houses().order().iter().copied().any(eligible) {
        return Vec::new();
    }
    let mut responses = Vec::new();
    for owner in sim.houses().order().iter().copied().filter(|&h| eligible(h)) {
        army::restore_runs(sim, owner, &mut responses);
    }
    responses.extend(flash_orders(sim, rules, frame, period, eligible));
    responses
}

fn flash_orders(
    sim: &Simulation,
    rules: &RuleSet,
    frame: u32,
    period: u32,
    eligible: impl Fn(InternedId) -> bool,
) -> Vec<Vec<CommandEnvelope>> {
    let entities = sim.entities();
    let mut flashes = Vec::new();
    for (target, status) in entities.values_of_category_with_status(EntityCategory::Unit) {
        let Some(d) = target.active_disguise() else {
            continue;
        };
        if !first_sample(
            frame,
            d.blink_timer().start_frame(),
            d.blink_remaining(frame),
            period,
        ) || !status.is_object_alive()
            || status.in_limbo()
            || status.is_dying()
            || !sim
                .houses()
                .get(&target.owner())
                .is_some_and(|h| !h.multiplay_passive() && !h.is_defeated())
        {
            continue;
        }
        let Some(ty) = sim.interner().object_type(target.type_ref(), rules) else {
            continue;
        };
        if ty.category == crate::rules::object_type::ObjectCategory::Vehicle
            && ty.disguise_when_still
            && ty.legal_target
            && !ty.invisible
            && !ty.immune
        {
            flashes.push((target, ty));
        }
    }
    if flashes.is_empty() {
        return Vec::new();
    }
    // Walk the entity slots once, even if many commanders see the same blink.
    // Dispatch in house order and keep the stable slot order within each house.
    let houses = sim.houses().order();
    let mut groups: BTreeMap<_, Vec<_>> = houses
        .iter()
        .copied()
        .filter(|&owner| eligible(owner))
        .map(|owner| (owner, Vec::new()))
        .collect();
    for slot in entities.live_slots() {
        let owner = slot.owner();
        let Some(group) = groups.get_mut(&owner) else {
            continue;
        };
        let mission = slot.hot().mission();
        let guard = |id: MissionId| {
            matches!(
                id.known(),
                Some(MissionType::Guard | MissionType::AreaGuard)
            )
        };
        if !matches!(
            slot.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        ) || !slot.hot().is_alive()
            || slot.status().in_limbo()
            || slot.status().is_dying()
            || !guard(mission.effective())
            // An order issued earlier this frame can still be waiting behind Guard.
            || (mission.queued() != MissionId::NONE && !guard(mission.queued()))
            || entities.attack_target_of(slot.id()).is_some()
            || crate::sim::commander_bridge::in_team(sim, slot.id())
        {
            continue;
        }
        let Some(actor) = slot.entity() else { continue };
        let mut best = None;
        for &(target, ty) in &flashes {
            let id = target.stable_id();
            let dx = i32::from(actor.position.rx()) - i32::from(target.position.rx());
            let dy = i32::from(actor.position.ry()) - i32::from(target.position.ry());
            if dx.abs() > LOCAL_CELLS
                || dy.abs() > LOCAL_CELLS
                || dx * dx + dy * dy > LOCAL_CELLS * LOCAL_CELLS
                || target.owner() == owner
                || sim
                    .house_alliances()
                    .is_allied(sim.interner(), owner, target.owner())
            {
                continue;
            }
            // Keep the screen's Hidden veto even though the blink admits
            // the disguise at the manual attack cursor.
            if target.visual_character(
                ty.cloaking_stages(rules.general.cloaking_stages),
                false,
                false,
                VisualCharacterQuery::screen(
                    true,
                    true,
                    sim.fog().senses_object_for_house(owner, target),
                    false,
                    sim.session().rule_policy().uses_campaign_discovery(),
                    false,
                ),
            ) == 5
            {
                continue;
            }
            let victim = entities.attack_target_of(id) == Some(TargetKind::Entity(slot.id()));
            // Only the unit under fire may close a short range gap.
            // A transient rearm can mask other weapon restrictions.
            if !matches!(
                sim.selected_weapon_fire_error(rules, slot.id(), TargetKind::Entity(id), !victim),
                FireError::Ok | FireError::Facing | FireError::Rotating
            ) {
                continue;
            }
            let key = (!victim, dx * dx + dy * dy, id);
            if best.is_none_or(|old| key < old) {
                best = Some(key);
            }
        }
        if let Some((_, _, target_id)) = best {
            // A damaged enemy can pass the repair weapon's fire check.
            let Some(ty) = sim.interner().object_type(actor.type_ref(), rules) else {
                continue;
            };
            if crate::sim::combat::combat_weapon::weapon_damage_value(
                actor,
                ty,
                entities,
                rules,
                sim.interner(),
            ) < 0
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
    }
    houses
        .iter()
        .filter_map(|owner| groups.remove(owner))
        .filter(|group| !group.is_empty())
        .collect()
}

#[cfg(all(test, tests_sim_commander))]
#[path = "mirage_tests.rs"]
mod tests;

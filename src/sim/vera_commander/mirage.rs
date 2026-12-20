//! A firing Mirage can be clicked between two strategic thinks. Sample once
//! per four frames, on the first sample after each shot (even the elite
//! weapon blinks for five). Never add this contact to the survey or memory.
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::mission_data::MissionType;
use crate::rules::vera_ai::AiProfile;
use crate::sim::cloak_disguise::VisualCharacterQuery;
use crate::sim::combat::{TargetKind, fire_error::FireError};
use crate::sim::command::Command;

const PERIOD: u32 = 4;
const LOCAL_CELLS: i32 = 8;

fn first_sample(frame: u32, start: i32, remaining: i32) -> bool {
    remaining > 0 && (1..=PERIOD).contains(&frame.wrapping_sub(start as u32))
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
    if !frame.is_multiple_of(PERIOD) {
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
        if ty.id.eq_ignore_ascii_case("MGTK")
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
    let mut groups = Vec::new();
    for &owner in sim.houses().order().iter().filter(|&&o| eligible(o)) {
        let mut group = Vec::new();
        for slot in entities.live_slots() {
            if slot.owner() != owner
                || !matches!(
                    slot.category(),
                    EntityCategory::Unit | EntityCategory::Infantry
                )
                || !slot.hot().is_alive()
                || slot.status().in_limbo()
                || slot.status().is_dying()
                || !matches!(
                    slot.hot().mission().effective().known(),
                    Some(MissionType::Guard | MissionType::AreaGuard)
                )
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
                    sim.selected_weapon_fire_error(
                        rules,
                        slot.id(),
                        TargetKind::Entity(id),
                        !victim
                    ),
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
        if !group.is_empty() {
            groups.push(group);
        }
    }
    groups
}

#[cfg(all(test, tests_sim_commander))]
#[path = "mirage_tests.rs"]
mod tests;

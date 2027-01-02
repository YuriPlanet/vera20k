//! An infantry disguise only fools the copied house and its allies.
//! Re-evaluate the next stretch of the walk, not the entire journey.
use super::*;

pub(super) fn guns<'a>(p: &'a Profiles, e: &'a Seen) -> impl Iterator<Item = &'a Profile> {
    let base = p.get(e.type_id);
    let main = e
        .cargo
        .first()
        .filter(|_| base.is_some_and(|g| g.gunner))
        .and_then(|&id| p.part(Part::Gunner(e.type_id, id)))
        .or(base);
    let riders = e
        .cargo
        .iter()
        .filter(move |_| base.is_some_and(|g| g.open_topped || g.occupy_fire))
        .filter_map(move |&id| p.part(Part::Rider(e.type_id, id)));
    main.into_iter().chain(riders)
}

pub(super) fn change<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &'a View,
    profiles: &Profiles,
    spy: &Own,
    next: (u16, u16),
    goal: Option<&Seen>,
) -> Option<&'a Seen> {
    let body = profiles.get(spy.type_id)?;
    let current = if spy.disguised_as_enemy {
        Some(sim.entities().get(spy.id)?.active_disguise()?.house()?)
    } else {
        None
    };
    let allied = |observer, uniform| {
        crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(sim.house_alliances()),
            sim.interner(),
            observer,
            uniform,
        )
    };
    // Estimate avoidable fire now and a few seconds ahead. A detector
    // still sees through every uniform. It needs a detour or an escort.
    let end = toward(spy.cell, next, 12);
    let mut fire = BTreeMap::<InternedId, (i64, i64)>::new();
    for e in view.contacts().filter(|e| e.hp > 0) {
        let here = distance_sq(e.cell, spy.cell);
        let along = distance_to_way_sq(e.cell, spy.cell, end);
        for gun in guns(profiles, e) {
            let r = gun.damaging_range[body.armor].clamp(0, 64);
            if gun.detect_disguise || r == 0 || along > (r + 2).pow(2) || gun.rate_vs(body) <= 0 {
                continue;
            }
            let rate = i64::from(gun.vs_ground[body.armor].max(0));
            if rate == 0 {
                continue;
            }
            let danger = fire.entry(e.owner).or_default();
            if here <= (r + 1).pow(2)
                && !sim
                    .fog()
                    .detects_disguise_for_house(e.owner, spy.cell.0, spy.cell.1)
            {
                danger.0 += rate;
            } else if !sim.fog().detects_disguise_for_house(e.owner, end.0, end.1) {
                danger.1 += rate;
            }
        }
    }
    let protection = |uniform| {
        let mut now = 0;
        let mut ahead = 0;
        for (&observer, &(near, far)) in &fire {
            if allied(observer, uniform) {
                now += near;
                ahead += far;
            }
        }
        (
            now,
            ahead,
            goal.is_some_and(|g| next == g.cell && allied(g.owner, uniform)),
        )
    };
    let keep = current.map(protection);
    let improves = |(now, ahead, door): (i64, i64, bool)| {
        // Keep the present cover through close calls. Do not trade
        // protection under live guns for a better uniform at the door.
        let Some(keep) = keep else { return true };
        if now != keep.0 {
            return now * 4 > keep.0 * 5;
        }
        if ahead != keep.1 {
            return ahead * 4 > keep.1 * 5;
        }
        door && !keep.2 && now == 0 && ahead == 0
    };
    // Re-dressing must not turn into a chase or a regular weapon attack.
    use crate::sim::combat::{
        TargetKind,
        combat_weapon::{attacker_facts_with_gattling_stage, select_weapon_against},
    };
    let actors = sim.entities();
    let (actor, hot) = actors.get_with_hot(spy.id)?;
    let ty = sim.interner().object_type(spy.type_id, rules)?;
    let facts = attacker_facts_with_gattling_stage(
        actor,
        hot.mission(),
        ty,
        actors.gattling(spy.id).stage(),
    );
    let can_copy = |id| {
        let (_, selected) = select_weapon_against(
            rules,
            actor,
            ty,
            &facts,
            Some(&TargetKind::Entity(id)),
            actors,
            sim.terrain_objects(),
            sim.overlay_grid(),
            sim.session().binary_frame(),
            sim.interner(),
            sim.resolved_terrain(),
            Some(sim.house_alliances()),
        )?;
        let w = selected?.weapon;
        (!w.never_use
            && super::super::model::copies_disguise(rules.weapon_warhead(w)?)
            && tactics::can_fire_now(sim, rules, spy.id, id))
        .then_some(())
    };
    let mut candidates = BTreeMap::new();
    view.contacts()
        .filter_map(|e| {
            if e.hp <= 0 || Some(e.owner) == current {
                return None;
            }
            let score = *candidates
                .entry(e.owner)
                .or_insert_with(|| protection(e.owner));
            if !improves(score)
                || profiles
                    .get(e.type_id)
                    .is_none_or(|p| p.spy || p.detect_disguise)
                || !sim.entities().get(e.id).is_some_and(|model| {
                    model.category().is_infantry()
                        && model.active_disguise().is_none()
                        && model.owner() == e.owner
                })
                || can_copy(e.id).is_none()
            {
                return None;
            }
            Some((
                (
                    score,
                    std::cmp::Reverse(distance_sq(e.cell, spy.cell)),
                    std::cmp::Reverse(e.id),
                ),
                e,
            ))
        })
        .max_by_key(|(key, _)| *key)
        .map(|(_, e)| e)
}

#[cfg(all(test, tests_sim_commander))]
#[path = "uniform_tests.rs"]
mod tests;

//! Phobos `NoRearm.*` / `NoReload.*` timer holds.
//!
//! `TechnoExt::UpdateRearmInEMPState` (`Ext/Techno/Body.Update.cpp:866-880`)
//! and `UpdateRearmInTemporal` (`:882-895`) hold a running rearm or
//! ammo-reload timer while the techno is EMP'd or deactivated, or while a
//! Temporal weapon holds it, by bumping the timer's start frame once per
//! visit. The four type keys (`Ext/TechnoType/Body.cpp:1054-1057`,
//! `Nullable<bool>`) fall back to `[General]` (`Ext/Rules/Body.cpp:383-386`).
//! Both guards use `TimerStruct::InProgress` (started with time left at the
//! current frame); an expired timer is complete, not in progress.

use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::world::Simulation;

impl Simulation {
    /// `TechnoExt::UpdateRearmInEMPState`: hold the timers while EMP'd or
    /// deactivated.
    pub fn update_rearm_in_emp_state(&mut self, id: u64, rules: &RuleSet, frame: i32) {
        update_rearm_in_emp_state(
            &mut self.substrate.entities,
            &self.interner,
            rules,
            id,
            frame,
        );
    }

    /// `TechnoExt::UpdateRearmInTemporal` on a Temporal weapon's held target.
    pub fn update_rearm_in_temporal(&mut self, target: u64, rules: &RuleSet, frame: i32) {
        update_rearm_in_temporal(
            &mut self.substrate.entities,
            &self.interner,
            rules,
            target,
            frame,
        );
    }
}

fn update_rearm_in_emp_state(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    frame: i32,
) {
    let under_emp_or_deactivated = entities
        .get(id)
        .is_some_and(|entity| entity.emp_remaining() > 0)
        || entities.is_offline(id);
    if !under_emp_or_deactivated {
        return;
    }
    hold_no_rearm_timers(entities, interner, rules, id, frame, |object, globals| {
        (
            object
                .phobos_no_rearm_under_emp
                .unwrap_or(globals.no_rearm_under_emp),
            object
                .phobos_no_reload_under_emp
                .unwrap_or(globals.no_reload_under_emp),
        )
    });
}

fn update_rearm_in_temporal(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    target: u64,
    frame: i32,
) {
    hold_no_rearm_timers(
        entities,
        interner,
        rules,
        target,
        frame,
        |object, globals| {
            (
                object
                    .phobos_no_rearm_temporal
                    .unwrap_or(globals.no_rearm_temporal),
                object
                    .phobos_no_reload_temporal
                    .unwrap_or(globals.no_reload_temporal),
            )
        },
    );
}

fn hold_no_rearm_timers(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    frame: i32,
    effective: impl Fn(
        &crate::rules::object_type::ObjectType,
        &crate::rules::phobos_globals::PhobosGlobals,
    ) -> (bool, bool),
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let (hold_rearm, hold_reload) = effective(object, &rules.phobos_globals);
    let Some((entity, rearm)) = entities.get_mut_with_rearm_timer(id) else {
        return;
    };
    if hold_rearm && rearm.timer().in_progress(frame) {
        rearm.delay_one_frame();
    }
    if hold_reload && entity.ammo_reload_in_progress(frame) {
        entity.delay_ammo_reload_one_frame();
    }
}

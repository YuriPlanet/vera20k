// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Narrow-component parallel ECS Phase 4b pure animation step.
//!
//! Splits per-frame `AnimClass::AI` visits into:
//! 1. [`compute_anim_batch`]: read-only parallel classification and local frame
//!    advance over [`AnimStore`] using the single-source-of-truth helpers in
//!    `anim_class::ai` (`deals_frame_damage`, `reaches_middle`,
//!    `advance_anim_boundary`, `trailer_cadence_matches`).
//! 2. [`apply_pure_anim_batch`]: deterministic commit of pure runtime deltas
//!    (`ClearFirstAiGuard`, `DecrementDelay`, `UpdateRuntime`) directly into
//!    [`AnimStore`], returning only deferred ids (spawning, damaging, bouncing,
//!    retiring, switching `Next=`, random loop delay, Ares alpha shapes,
//!    flaming guys, DropZone, animated Tiberium, `HideIfNoOre`, `MakeInfantry`)
//!    for serial `visit_anim` in exact `LogicVector` order.
//! 3. Deferred anims whose visit only steps to their last frame and retires
//!    them are marked [`AnimPlan::CompletePlain`]. Their ordered turn reads
//!    [`plain_completion`] again from the anim as it then stands and, when it
//!    still holds, retires the anim without the general visit's dispatch.
//!
//! ## Dependency rules
//! - Part of `sim/anim_class/`; takes only narrow component borrows and never
//!   names `Simulation`.
//! - Pure anim classification never queries map cells or stamps `SharedCellDummy`.

use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::ai::{
    AnimBoundary, advance_runtime_boundary, deals_frame_damage, is_middle_frame,
    trailer_cadence_matches,
};
use crate::sim::anim_class::{AnimId, AnimObject, AnimRuntime, AnimStore};
use crate::sim::intern::StringInterner;
use crate::sim::world::DeferredDeleteQueue;

/// Read-only narrow-component view consumed by [`compute_anim_batch`].
pub(crate) struct ParallelAnimView<'a> {
    pub(crate) anims: &'a AnimStore,
    pub(crate) pending_delete: &'a DeferredDeleteQueue,
    pub(crate) interner: &'a StringInterner,
    pub(crate) rules: &'a RuleSet,
    pub(crate) binary_frame: u32,
    pub(crate) has_overlay_registry: bool,
}

/// Deterministic Phase 4b plan for one active Anim id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AnimPlan {
    /// Anim is waiting on its frame timer (or paused / pending delete) with
    /// zero mutations and no touch-log note.
    NoOp,
    /// Clear `runtime.first_ai_guard` and return.
    ClearFirstAiGuard,
    /// Decrement `runtime.delay_remaining` (strictly without reaching 0).
    DecrementDelay,
    /// Commit pure frame/boundary advance with zero world callbacks or RNG draws.
    UpdateRuntime(AnimRuntime),
    /// The visit steps to the anim's last frame, and retiring the anim is all
    /// it does past that step: no `Next=` type, no `MakeInfantry=`, damage,
    /// Middle, trailer, bounce or random loop pause. Deferred like
    /// [`Self::Deferred`]; its ordered turn reads [`plain_completion`] again
    /// from the anim as it then stands, since an earlier turn may have changed
    /// the anim, and takes the full visit unless it still holds.
    CompletePlain,
    /// Needs serial `visit_anim` in exact `LogicVector` order.
    Deferred,
}

/// One Anim id left for its ordered turn by [`apply_pure_anim_batch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeferredAnim {
    pub(crate) id: AnimId,
    /// Planned [`AnimPlan::CompletePlain`]: the turn may take the plain
    /// retirement, after reading [`plain_completion`] again.
    pub(crate) completes_plainly: bool,
}

impl ParallelAnimView<'_> {
    /// [`plain_completion`] of the stored anim `id` as the view's world now
    /// stands, for its ordered turn; `None` for an anim no longer stored.
    pub(crate) fn plain_completion_of(&self, id: AnimId) -> Option<AnimRuntime> {
        let anim = self.anims.get(id)?;
        plain_completion(
            anim,
            self.interner,
            self.rules,
            self.binary_frame,
            self.has_overlay_registry,
            || self.pending_delete.contains_object(&id),
        )
    }
}

/// Evaluate all Phase 4b active Anim ids in parallel.
pub(crate) fn compute_anim_batch(
    view: &ParallelAnimView<'_>,
    anim_ids: &[AnimId],
) -> Vec<AnimPlan> {
    crate::sim::parallel::map(anim_ids, |&id| compute_anim_one(view, id))
}

fn compute_anim_one(view: &ParallelAnimView<'_>, id: AnimId) -> AnimPlan {
    let Some(anim) = view.anims.get(id) else {
        return AnimPlan::NoOp;
    };
    match classify_clock(
        anim,
        view.interner,
        view.rules,
        view.binary_frame,
        view.has_overlay_registry,
        || view.pending_delete.contains_object(&id),
    ) {
        Clock::Plan(plan) => plan,
        Clock::CompletesPlainly(_) => AnimPlan::CompletePlain,
    }
}

/// Independent of the store and of world ownership. Pending deletion is
/// queried only on a due frame, after the first visit and delay gates. A
/// plain completion is [`AnimPlan::Deferred`] here: only the shared Phase 4b
/// turn has a plain retirement.
#[allow(dead_code)]
pub(super) fn plan_clock(
    anim: &AnimObject,
    interner: &StringInterner,
    rules: &RuleSet,
    binary_frame: u32,
    has_overlay_registry: bool,
    pending_delete: impl FnOnce() -> bool,
) -> AnimPlan {
    match classify_clock(
        anim,
        interner,
        rules,
        binary_frame,
        has_overlay_registry,
        pending_delete,
    ) {
        Clock::Plan(plan) => plan,
        Clock::CompletesPlainly(_) => AnimPlan::Deferred,
    }
}

/// Variant of [`plan_clock`] using a caller-cached config lookup for hot local
/// presentation batches.
pub(super) fn plan_clock_resolved(
    anim: &AnimObject,
    config: &crate::rules::art_data::AnimTypeRuntimeConfig,
    is_drop_zone: bool,
    ares: bool,
    kratos_takeover: bool,
    binary_frame: u32,
    has_overlay_registry: bool,
) -> AnimPlan {
    match classify_clock_resolved(
        anim,
        config,
        is_drop_zone,
        ares,
        kratos_takeover,
        binary_frame,
        has_overlay_registry,
        || false,
    ) {
        Clock::Plan(plan) => plan,
        Clock::CompletesPlainly(_) => AnimPlan::Deferred,
    }
}

/// The runtime the anim's visit leaves when that visit completes it plainly
/// ([`AnimPlan::CompletePlain`]), read from `anim` as it stands; `None` when
/// the visit would do anything else.
pub(crate) fn plain_completion(
    anim: &AnimObject,
    interner: &StringInterner,
    rules: &RuleSet,
    binary_frame: u32,
    has_overlay_registry: bool,
    pending_delete: impl FnOnce() -> bool,
) -> Option<AnimRuntime> {
    match classify_clock(
        anim,
        interner,
        rules,
        binary_frame,
        has_overlay_registry,
        pending_delete,
    ) {
        Clock::CompletesPlainly(runtime) => Some(runtime),
        Clock::Plan(_) => None,
    }
}

/// What one visit of an anim does to its clock.
enum Clock {
    Plan(AnimPlan),
    /// The visit's frame step completes the anim and retiring it is the
    /// visit's only other work ([`AnimPlan::CompletePlain`]); the runtime
    /// after the step.
    CompletesPlainly(AnimRuntime),
}

fn classify_clock(
    anim: &AnimObject,
    interner: &StringInterner,
    rules: &RuleSet,
    binary_frame: u32,
    has_overlay_registry: bool,
    pending_delete: impl FnOnce() -> bool,
) -> Clock {
    let Some(config_handle) = interner.anim_type_config_handle(anim.type_id, rules) else {
        return Clock::Plan(AnimPlan::Deferred);
    };
    let config = rules.art().anim_config(config_handle);
    let is_drop_zone = interner.is_drop_zone_anim(config_handle, rules);
    let kratos_takeover =
        rules.kratos() && rules.combat_damage.allow_anim_damage_take_over_by_kratos;
    classify_clock_resolved(
        anim,
        config,
        is_drop_zone,
        rules.ares(),
        kratos_takeover,
        binary_frame,
        has_overlay_registry,
        pending_delete,
    )
}

fn classify_clock_resolved(
    anim: &AnimObject,
    config: &crate::rules::art_data::AnimTypeRuntimeConfig,
    is_drop_zone: bool,
    ares: bool,
    kratos_takeover: bool,
    binary_frame: u32,
    has_overlay_registry: bool,
    pending_delete: impl FnOnce() -> bool,
) -> Clock {
    if (kratos_takeover && config.kratos_anim_damage_candidate())
        || config.is_flaming_guy
        || (ares && !config.alpha_image.is_empty())
        || (config.hide_if_no_ore && has_overlay_registry)
        || config.make_infantry != -1
        || anim.bounce.is_some()
        || anim.runtime.inactive
    {
        return Clock::Plan(AnimPlan::Deferred);
    }
    if config.trailer_anim.is_some()
        && trailer_cadence_matches(
            u64::from(binary_frame),
            config.trailer_seperation,
            ares,
        )
    {
        return Clock::Plan(AnimPlan::Deferred);
    }
    if is_drop_zone {
        return Clock::Plan(AnimPlan::Deferred);
    }

    if anim.runtime.first_ai_guard {
        return Clock::Plan(AnimPlan::ClearFirstAiGuard);
    }
    if anim.runtime.delay_remaining != 0 {
        return Clock::Plan(if anim.runtime.delay_remaining == 1 {
            AnimPlan::Deferred
        } else {
            AnimPlan::DecrementDelay
        });
    }

    let current_frame = binary_frame as i32;
    let paused = anim.runtime.paused || anim.runtime.temporal_paused;
    let waits =
        paused || anim.runtime.rate_reload == 0 || !anim.runtime.frame_timer.expired(current_frame);
    if waits && !config.is_animated_tiberium {
        return Clock::Plan(AnimPlan::NoOp);
    }
    if pending_delete() {
        return Clock::Plan(AnimPlan::NoOp);
    }
    if config.is_animated_tiberium || config.is_veins {
        return Clock::Plan(AnimPlan::Deferred);
    }
    if waits {
        return Clock::Plan(AnimPlan::NoOp);
    }

    let mut runtime = anim.runtime.clone();
    runtime
        .frame_timer
        .start(current_frame, i32::from(runtime.rate_reload));
    runtime.current_frame = runtime.current_frame.wrapping_add(runtime.frame_step);
    // Bounce objects have already been deferred above.
    if deals_frame_damage(config, anim) || is_middle_frame(config, runtime.current_frame) {
        return Clock::Plan(AnimPlan::Deferred);
    }
    match advance_runtime_boundary(
        &mut runtime,
        anim.effective_end,
        anim.effective_loop_end,
        config,
    ) {
        AnimBoundary::Continue | AnimBoundary::Bounce => {
            Clock::Plan(AnimPlan::UpdateRuntime(runtime))
        }
        AnimBoundary::Loop if config.random_loop_delay.is_none() => {
            Clock::Plan(AnimPlan::UpdateRuntime(runtime))
        }
        // `MakeInfantry=` types were deferred above, so without `Next=` the
        // visit's only work past this step is the retirement.
        AnimBoundary::Complete if config.next.is_none() => Clock::CompletesPlainly(runtime),
        AnimBoundary::Loop | AnimBoundary::Complete => Clock::Plan(AnimPlan::Deferred),
    }
}

/// Commit all pure Phase 4b anim updates in exact `anim_ids` order and return
/// the deferred Anim ids, in that order, for their ordered turns.
pub(crate) fn apply_pure_anim_batch(
    anims: &mut AnimStore,
    anim_ids: &[AnimId],
    plans: &[AnimPlan],
) -> Vec<DeferredAnim> {
    let mut deferred = Vec::new();
    for (&id, plan) in anim_ids.iter().zip(plans) {
        match plan {
            AnimPlan::Deferred => deferred.push(DeferredAnim {
                id,
                completes_plainly: false,
            }),
            AnimPlan::CompletePlain => deferred.push(DeferredAnim {
                id,
                completes_plainly: true,
            }),
            AnimPlan::NoOp => {}
            _ => anims.apply_clock(id, plan),
        }
    }
    deferred
}

/// The writes the visit of a plainly completing anim makes before retiring
/// it: the runtime its frame step leaves ([`plain_completion`]) and the
/// completion mark, through the store's mutable lookup as the visit takes
/// them. The caller retires the anim next, as the visit does.
pub(crate) fn mark_plain_completion(anims: &mut AnimStore, id: AnimId, runtime: AnimRuntime) {
    if let Some(anim) = anims.get_mut(id) {
        anim.runtime = runtime;
        anim.completed = true;
    }
}

impl AnimPlan {
    pub(super) fn apply_clock(&self, runtime: &mut AnimRuntime) {
        match self {
            Self::NoOp => {}
            Self::ClearFirstAiGuard => runtime.first_ai_guard = false,
            Self::DecrementDelay => {
                runtime.delay_remaining = runtime.delay_remaining.wrapping_sub(1);
            }
            Self::UpdateRuntime(updated) => runtime.clone_from(updated),
            Self::CompletePlain | Self::Deferred => {
                unreachable!("deferred visits run in creation order")
            }
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::anim_class::AnimWorldCoord;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::components::AnimClassSpawnDescriptor;
    use crate::sim::world::{FrameEffects, Simulation};

    fn anim_rules() -> RuleSet {
        let rules_ini = clear_ground_ini("[Animations]\n0=PUFF\n1=DONE\n");
        let art_ini = IniFile::from_str(
            "[PUFF]\nRate=450\nStart=0\nEnd=10\nLoopCount=1\n\
             [DONE]\nRate=900\nStart=0\nEnd=1\nLoopCount=1\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .expect("parse anim rules");
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("PUFF", 11);
        art.bind_anim_frame_count_for_test("DONE", 2);
        rules.install_art_fixture(art);
        rules
    }

    fn descriptor(
        sim: &mut Simulation,
        rules: &RuleSet,
        name: &str,
        delay: u16,
    ) -> AnimClassSpawnDescriptor {
        let type_name = sim.interner.intern(name);
        sim.interner.cover_types(rules);
        AnimClassSpawnDescriptor {
            type_name,
            rx: 10,
            ry: 10,
            sub_x: crate::util::fixed_math::SIM_ZERO,
            sub_y: crate::util::fixed_math::SIM_ZERO,
            z: 0,
            delay,
            loop_count: 1,
            draw_flags: 0,
            z_adjust: 0,
            reverse: false,
            use_cell_drawer: false,
            terrain_attached: false,
            draw_runtime: Default::default(),
            owner: None,
        }
    }

    fn spawn_anim(sim: &mut Simulation, rules: &RuleSet, name: &str, delay: u16) -> AnimId {
        let desc = descriptor(sim, rules, name, delay);
        sim.spawn_anim_at_world(
            rules,
            desc,
            AnimWorldCoord {
                x: 10 * 256,
                y: 10 * 256,
                z: 0,
            },
        )
        .expect("spawn anim")
    }

    /// A PUFF due at frame 1 on its last frame step: one loop left and its
    /// stage one short of its end, past its Middle frame (5 of 11 frames).
    fn completing_puff(sim: &mut Simulation, rules: &RuleSet) -> AnimId {
        let id = spawn_anim(sim, rules, "PUFF", 0);
        let anim = sim.substrate.anims.get_mut(id).unwrap();
        anim.runtime.first_ai_guard = false;
        anim.runtime.rate_reload = 1;
        anim.runtime.frame_timer.start(0, 0);
        anim.runtime.current_frame = 9;
        anim.runtime.loop_remaining = 1;
        anim.effective_end = 10;
        sim.session.set_binary_frame_for_test(1);
        id
    }

    fn view_of<'a>(sim: &'a Simulation, rules: &'a RuleSet) -> ParallelAnimView<'a> {
        ParallelAnimView {
            anims: &sim.substrate.anims,
            pending_delete: &sim.substrate.pending_delete,
            interner: &sim.interner,
            rules,
            binary_frame: sim.session.binary_frame(),
            has_overlay_registry: false,
        }
    }

    #[test]
    fn plain_completion_retires_like_the_ordered_visit() {
        let rules = anim_rules();
        let mut fast = rival_arena(&rules, 0x85);
        let mut ordered = rival_arena(&rules, 0x85);
        let id = completing_puff(&mut fast, &rules);
        assert_eq!(completing_puff(&mut ordered, &rules), id);

        let plans = compute_anim_batch(&view_of(&fast, &rules), &[id]);
        assert_eq!(plans, [AnimPlan::CompletePlain]);
        assert_eq!(
            apply_pure_anim_batch(&mut fast.substrate.anims, &[id], &plans),
            [DeferredAnim {
                id,
                completes_plainly: true,
            }]
        );
        // The store's own clock, which presentation anims take, keeps the
        // ordered visit for it.
        let anim = fast.substrate.anims.get(id).unwrap();
        assert_eq!(
            plan_clock(anim, &fast.interner, &rules, 1, false, || false),
            AnimPlan::Deferred
        );

        // Its turn reads the completion again, then writes and retires the
        // anim as the ordered visit does.
        let runtime = view_of(&fast, &rules)
            .plain_completion_of(id)
            .expect("nothing changed the anim before its turn");
        mark_plain_completion(&mut fast.substrate.anims, id, runtime);
        fast.destroy_anim_with_context(id, &rules);
        ordered
            .visit_anim(id, &rules, None, &mut FrameEffects::default())
            .unwrap();

        assert_eq!(fast.substrate.anims.get(id), ordered.substrate.anims.get(id));
        assert!(
            fast.substrate
                .anims
                .get(id)
                .is_none_or(|anim| anim.completed && anim.runtime.loop_remaining == 0)
        );
        assert_eq!(
            fast.substrate.pending_delete.contains_object(&id),
            ordered.substrate.pending_delete.contains_object(&id)
        );
        assert_eq!(
            format!("{:?}", fast.sound_events.as_slice()),
            format!("{:?}", ordered.sound_events.as_slice())
        );
        assert_eq!(fast.state_hash(), ordered.state_hash());
    }

    /// The turn reads a planned plain completion again: an anim an earlier
    /// turn held, made inactive or retired takes the full visit instead.
    #[test]
    fn a_plain_completion_changed_before_its_turn_takes_the_full_visit() {
        let rules = anim_rules();
        let mut sim = rival_arena(&rules, 0x86);
        let id = completing_puff(&mut sim, &rules);
        assert_eq!(
            compute_anim_batch(&view_of(&sim, &rules), &[id]),
            [AnimPlan::CompletePlain]
        );

        sim.substrate.anims.get_mut(id).unwrap().runtime.paused = true;
        assert_eq!(view_of(&sim, &rules).plain_completion_of(id), None);
        sim.substrate.anims.get_mut(id).unwrap().runtime.paused = false;

        sim.substrate.anims.get_mut(id).unwrap().runtime.inactive = true;
        assert_eq!(view_of(&sim, &rules).plain_completion_of(id), None);
        sim.substrate.anims.get_mut(id).unwrap().runtime.inactive = false;
        assert!(view_of(&sim, &rules).plain_completion_of(id).is_some());

        sim.destroy_anim_with_context(id, &rules);
        assert_eq!(view_of(&sim, &rules).plain_completion_of(id), None);
    }

    #[test]
    fn presentation_clocks_match_ordered_visits_through_expiry_and_compaction() {
        let rules = anim_rules();
        let mut batch = rival_arena(&rules, 0x83);
        let mut ordered = rival_arena(&rules, 0x83);
        for sim in [&mut batch, &mut ordered] {
            sim.present_effect_anims();
            for index in 0..1543 {
                let name = if index % 3 == 0 { "DONE" } else { "PUFF" };
                let desc = descriptor(sim, &rules, name, (index % 5) as u16);
                let id = sim.spawn_effect_anim_object(&rules, desc).unwrap();
                assert!(sim.substrate.anims.get(id).unwrap().is_presentation());
            }
        }
        let mut skipped = 0;
        let mut callbacks = 0;
        for frame in 1..=35 {
            ordered.session.set_binary_frame_for_test(frame);
            batch.session.set_binary_frame_for_test(frame);
            let all = ordered.substrate.anims.local_ids();
            let pending =
                batch
                    .substrate
                    .anims
                    .advance_local_clocks(&batch.interner, &rules, frame, false);
            assert!(pending.windows(2).all(|pair| pair[0] < pair[1]));
            skipped += all.len() - pending.len();
            callbacks += pending.len();
            for (sim, ids) in [(&mut ordered, all), (&mut batch, pending)] {
                for id in ids {
                    sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
                        .unwrap();
                }
            }
            assert!(
                batch
                    .substrate
                    .anims
                    .local_iter()
                    .eq(ordered.substrate.anims.local_iter())
            );
            assert_eq!(
                batch.substrate.anims.drain_local_deletes(),
                ordered.substrate.anims.drain_local_deletes()
            );
        }
        assert!(skipped > 1543 && callbacks >= 1543);
        assert!(batch.substrate.anims.local_ids().is_empty());
    }

    #[test]
    fn pure_anim_first_guard_delay_and_frame_advance_match_serial() {
        let rules = anim_rules();
        let mut sim_par = rival_arena(&rules, 0x81);
        let mut sim_ser = rival_arena(&rules, 0x81);
        let id_par = spawn_anim(&mut sim_par, &rules, "PUFF", 3);
        let id_ser = spawn_anim(&mut sim_ser, &rules, "PUFF", 3);
        use crate::sim::anim_class::AnimTouchReader;
        use crate::sim::touch_log::Touched;

        let reader = AnimTouchReader::ExpiryListeners;
        let _ = sim_par.substrate.anims.take_touched(reader);
        assert_eq!(id_par, id_ser);

        // Step 1: first_ai_guard clears purely.
        let plans = {
            let view = ParallelAnimView {
                anims: &sim_par.substrate.anims,
                pending_delete: &sim_par.substrate.pending_delete,
                interner: &sim_par.interner,
                rules: &rules,
                binary_frame: sim_par.session.binary_frame(),
                has_overlay_registry: false,
            };
            compute_anim_batch(&view, &[id_par])
        };
        assert_eq!(plans, vec![AnimPlan::ClearFirstAiGuard]);
        assert!(apply_pure_anim_batch(&mut sim_par.substrate.anims, &[id_par], &plans).is_empty());
        sim_ser
            .visit_anim(id_ser, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(
            sim_par.substrate.anims.get(id_par).unwrap().runtime,
            sim_ser.substrate.anims.get(id_ser).unwrap().runtime
        );

        // Step 2: delay_remaining == 3 -> decrements to 2 purely.
        let plans = {
            let view = ParallelAnimView {
                anims: &sim_par.substrate.anims,
                pending_delete: &sim_par.substrate.pending_delete,
                interner: &sim_par.interner,
                rules: &rules,
                binary_frame: sim_par.session.binary_frame(),
                has_overlay_registry: false,
            };
            compute_anim_batch(&view, &[id_par])
        };
        assert_eq!(plans, vec![AnimPlan::DecrementDelay]);
        assert!(apply_pure_anim_batch(&mut sim_par.substrate.anims, &[id_par], &plans).is_empty());
        sim_ser
            .visit_anim(id_ser, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(
            sim_par.substrate.anims.get(id_par).unwrap().runtime,
            sim_ser.substrate.anims.get(id_ser).unwrap().runtime
        );

        // Step 3: delay_remaining == 2 -> decrements to 1 purely; next step hits
        // delay_remaining == 1 (triggers anim_start) and defers cleanly.
        let plans = {
            let view = ParallelAnimView {
                anims: &sim_par.substrate.anims,
                pending_delete: &sim_par.substrate.pending_delete,
                interner: &sim_par.interner,
                rules: &rules,
                binary_frame: sim_par.session.binary_frame(),
                has_overlay_registry: false,
            };
            compute_anim_batch(&view, &[id_par])
        };
        assert_eq!(plans, vec![AnimPlan::DecrementDelay]);
        assert!(apply_pure_anim_batch(&mut sim_par.substrate.anims, &[id_par], &plans).is_empty());

        assert!(matches!(
            sim_par.substrate.anims.take_touched(reader),
            Touched::Ids(ids) if ids.is_empty()
        ));

        let plans_start = {
            let view = ParallelAnimView {
                anims: &sim_par.substrate.anims,
                pending_delete: &sim_par.substrate.pending_delete,
                interner: &sim_par.interner,
                rules: &rules,
                binary_frame: sim_par.session.binary_frame(),
                has_overlay_registry: false,
            };
            compute_anim_batch(&view, &[id_par])
        };
        assert_eq!(plans_start, vec![AnimPlan::Deferred]);
    }

    #[test]
    fn due_veins_animation_keeps_the_ordered_attack_callback() {
        let ini = clear_ground_ini("[Animations]\n0=VEIN\n");
        let art = IniFile::from_str("[VEIN]\nRate=900\nStart=0\nEnd=10\nIsVeins=yes\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("VEIN", 11);
        rules.install_art_fixture(registry);
        let mut sim = rival_arena(&rules, 0x84);
        let id = spawn_anim(&mut sim, &rules, "VEIN", 0);
        let anim = sim.substrate.anims.get_mut(id).unwrap();
        anim.runtime.first_ai_guard = false;
        anim.runtime.rate_reload = 1;
        anim.runtime.current_frame = 1;
        anim.runtime.frame_timer.start(0, 1);
        let mut view = ParallelAnimView {
            anims: &sim.substrate.anims,
            pending_delete: &sim.substrate.pending_delete,
            interner: &sim.interner,
            rules: &rules,
            binary_frame: 0,
            has_overlay_registry: false,
        };
        assert_eq!(compute_anim_batch(&view, &[id]), [AnimPlan::NoOp]);
        view.binary_frame = 1;
        assert_eq!(compute_anim_batch(&view, &[id]), [AnimPlan::Deferred]);
    }

    #[test]
    fn completing_anim_and_waiting_anim_classify_cleanly() {
        let rules = anim_rules();
        let mut sim = rival_arena(&rules, 0x82);
        let puff = spawn_anim(&mut sim, &rules, "PUFF", 0);
        let done = spawn_anim(&mut sim, &rules, "DONE", 0);
        // Clear first_ai_guard and set frame_timer expired on both.
        if let Some(a) = sim.substrate.anims.get_mut(puff) {
            a.runtime.first_ai_guard = false;
            a.runtime.rate_reload = 2;
            a.runtime.frame_timer.start(0, 2);
            a.runtime.current_frame = 2;
            a.effective_end = 10;
        }
        if let Some(a) = sim.substrate.anims.get_mut(done) {
            a.runtime.first_ai_guard = false;
            a.runtime.rate_reload = 1;
            a.runtime.frame_timer.start(0, 0);
            a.runtime.current_frame = 0;
            a.effective_end = 1;
            a.runtime.loop_remaining = 1;
        }

        // At frame 1: puff waits (timer started at 0, delay 2 -> expires at 2),
        // done reaches effective_end == 1 and completes -> Deferred.
        let plans = {
            let view = ParallelAnimView {
                anims: &sim.substrate.anims,
                pending_delete: &sim.substrate.pending_delete,
                interner: &sim.interner,
                rules: &rules,
                binary_frame: 1,
                has_overlay_registry: false,
            };
            compute_anim_batch(&view, &[puff, done])
        };
        assert_eq!(plans[0], AnimPlan::NoOp);
        assert_eq!(plans[1], AnimPlan::Deferred);

        // At frame 2: puff advances purely to frame 3.
        let plans2 = {
            let view = ParallelAnimView {
                anims: &sim.substrate.anims,
                pending_delete: &sim.substrate.pending_delete,
                interner: &sim.interner,
                rules: &rules,
                binary_frame: 2,
                has_overlay_registry: false,
            };
            compute_anim_batch(&view, &[puff])
        };
        assert!(matches!(
            plans2[0],
            AnimPlan::UpdateRuntime(ref rt) if rt.current_frame == 3
        ));
    }

    #[test]
    fn loop_damage_and_middle_anim_classify_pure_vs_deferred() {
        let rules_ini = clear_ground_ini("[Animations]\n0=LOOP\n1=HURT\n2=MID\n");
        let art_ini = IniFile::from_str(
            "[LOOP]\nRate=900\nStart=0\nEnd=2\nLoopStart=0\nLoopEnd=2\nLoopCount=3\n\
             [HURT]\nRate=900\nStart=0\nEnd=4\nDamage=10\n\
             [MID]\nRate=900\nStart=0\nEnd=4\nMiddleFrame=2\nNext=LOOP\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .expect("parse anim rules");
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("LOOP", 3);
        art.bind_anim_frame_count_for_test("HURT", 5);
        art.bind_anim_frame_count_for_test("MID", 5);
        rules.install_art_fixture(art);

        let mut sim = rival_arena(&rules, 0x83);
        let looping = spawn_anim(&mut sim, &rules, "LOOP", 0);
        let hurt = spawn_anim(&mut sim, &rules, "HURT", 0);
        let mid = spawn_anim(&mut sim, &rules, "MID", 0);
        if let Some(a) = sim.substrate.anims.get_mut(looping) {
            a.runtime.first_ai_guard = false;
            a.runtime.rate_reload = 1;
            a.runtime.frame_timer.start(0, 0);
            a.runtime.current_frame = 2;
            a.effective_end = 2;
            a.runtime.loop_remaining = 3;
        }
        if let Some(a) = sim.substrate.anims.get_mut(hurt) {
            a.runtime.first_ai_guard = false;
            a.runtime.rate_reload = 1;
            a.runtime.frame_timer.start(0, 0);
            a.runtime.current_frame = 1;
            a.effective_end = 4;
        }
        if let Some(a) = sim.substrate.anims.get_mut(mid) {
            a.runtime.first_ai_guard = false;
            a.runtime.rate_reload = 1;
            a.runtime.frame_timer.start(0, 0);
            a.runtime.current_frame = 1;
            a.effective_end = 4;
        }

        let plans = {
            let view = ParallelAnimView {
                anims: &sim.substrate.anims,
                pending_delete: &sim.substrate.pending_delete,
                interner: &sim.interner,
                rules: &rules,
                binary_frame: 1,
                has_overlay_registry: false,
            };
            compute_anim_batch(&view, &[looping, hurt, mid])
        };
        assert!(matches!(
            plans[0],
            AnimPlan::UpdateRuntime(ref rt) if rt.current_frame == 0 && rt.loop_remaining == 2
        ));
        assert_eq!(plans[1], AnimPlan::Deferred);
        assert_eq!(plans[2], AnimPlan::Deferred);
    }

    #[test]
    fn ares_anim_runs_plain_anims_in_parallel_and_defers_only_alpha_image() {
        let rules_ini = clear_ground_ini(
            "[General]\nAres=yes\n\
             [Animations]\n0=PLAIN\n1=GLOW\n\
             [GLOW]\nAlphaImage=ALPHALGT\n",
        );
        let art_ini = IniFile::from_str(
            "[PLAIN]\nRate=450\nStart=0\nEnd=10\nLoopCount=1\n\
             [GLOW]\nRate=450\nStart=0\nEnd=10\nLoopCount=1\nAlphaImage=ALPHALGT\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .expect("parse ares anim rules");
        assert!(rules.ares());
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("PLAIN", 11);
        art.bind_anim_frame_count_for_test("GLOW", 11);
        rules.install_art_fixture(art);

        let mut sim = rival_arena(&rules, 0x83);
        let plain = spawn_anim(&mut sim, &rules, "PLAIN", 0);
        let glow = spawn_anim(&mut sim, &rules, "GLOW", 0);
        let plans = {
            let view = ParallelAnimView {
                anims: &sim.substrate.anims,
                pending_delete: &sim.substrate.pending_delete,
                interner: &sim.interner,
                rules: &rules,
                binary_frame: sim.session.binary_frame(),
                has_overlay_registry: false,
            };
            compute_anim_batch(&view, &[plain, glow])
        };
        assert_eq!(plans[0], AnimPlan::ClearFirstAiGuard);
        assert_eq!(plans[1], AnimPlan::Deferred);
    }

    #[test]
    fn attached_presentation_clocks_advance_in_parallel_and_retire_on_owner_expiry() {
        let rules_ini = clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=200\n\
             [Animations]\n0=PUFF\n",
        );
        let art_ini = IniFile::from_str("[PUFF]\nRate=900\nStart=0\nEnd=6\nLoopCount=1\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .expect("parse attached anim rules");
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("PUFF", 7);
        rules.install_art_fixture(art);

        let mut batch = rival_arena(&rules, 0x89);
        let mut ordered = rival_arena(&rules, 0x89);
        let mut owners = Vec::new();
        for sim in [&mut batch, &mut ordered] {
            sim.present_effect_anims();
            let owner_a = sim
                .spawn_object("TANK", "Americans", 10, 10, 0, &rules)
                .unwrap();
            let owner_b = sim
                .spawn_object("TANK", "Americans", 12, 10, 0, &rules)
                .unwrap();
            if owners.is_empty() {
                owners.push(owner_a);
                owners.push(owner_b);
            }
            for i in 0..160 {
                let mut desc = descriptor(sim, &rules, "PUFF", 0);
                desc.owner = Some(if i % 2 == 0 { owner_a } else { owner_b });
                let id = sim.spawn_effect_anim_object(&rules, desc).unwrap();
                assert!(sim.substrate.anims.get(id).unwrap().is_presentation());
                assert!(sim.substrate.anims.get(id).unwrap().owner_entity().is_some());
            }
        }
        let mut parallel_skipped = 0usize;
        for frame in 1..=12 {
            if frame == 3 {
                // Expiring owner_b must immediately mark its attached presentation anims inactive.
                batch.uninit_with_rules(owners[1], &rules);
                ordered.uninit_with_rules(owners[1], &rules);
            }
            ordered.session.set_binary_frame_for_test(frame);
            batch.session.set_binary_frame_for_test(frame);
            let all = ordered.substrate.anims.local_ids();
            let pending =
                batch
                    .substrate
                    .anims
                    .advance_local_clocks(&batch.interner, &rules, frame, false);
            assert!(pending.windows(2).all(|pair| pair[0] < pair[1]));
            parallel_skipped += all.len() - pending.len();
            for (sim, ids) in [(&mut ordered, all), (&mut batch, pending)] {
                for id in ids {
                    if crate::sim::anim_class::presentation_anim_orphaned(
                        &sim.substrate.entities,
                        &sim.substrate.anims,
                        id,
                    ) {
                        sim.destroy_anim_with_context(id, &rules);
                        continue;
                    }
                    sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
                        .unwrap();
                }
            }
            assert!(
                batch
                    .substrate
                    .anims
                    .local_iter()
                    .eq(ordered.substrate.anims.local_iter()),
                "attached presentation anims diverged on frame {frame}"
            );
            assert_eq!(
                batch.substrate.anims.drain_local_deletes(),
                ordered.substrate.anims.drain_local_deletes(),
                "attached local deletes diverged on frame {frame}"
            );
        }
        assert!(
            parallel_skipped > 400,
            "expected live attached presentation anims to advance in parallel, skipped={parallel_skipped}"
        );
        assert!(batch.substrate.anims.local_ids().is_empty());
    }
}

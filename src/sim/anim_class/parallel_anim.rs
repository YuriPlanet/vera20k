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
    /// Needs serial `visit_anim` in exact `LogicVector` order.
    Deferred,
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
    plan_clock(
        anim,
        view.interner,
        view.rules,
        view.binary_frame,
        view.has_overlay_registry,
        || view.pending_delete.contains_object(&id),
    )
}

/// Independent of the store and of world ownership. Pending deletion is
/// queried only on a due frame, after the first visit and delay gates.
pub(super) fn plan_clock(
    anim: &AnimObject,
    interner: &StringInterner,
    rules: &RuleSet,
    binary_frame: u32,
    has_overlay_registry: bool,
    pending_delete: impl FnOnce() -> bool,
) -> AnimPlan {
    let Some(config_handle) = interner.anim_type_config_handle(anim.type_id, rules) else {
        return AnimPlan::Deferred;
    };
    let config = rules.art().anim_config(config_handle);
    let ares = rules.ares();

    if config.is_flaming_guy
        || (ares && !config.alpha_image.is_empty())
        || (config.hide_if_no_ore && has_overlay_registry)
        || config.make_infantry != -1
        || anim.bounce.is_some()
        || anim.runtime.inactive
    {
        return AnimPlan::Deferred;
    }
    if config.trailer_anim.is_some()
        && trailer_cadence_matches(
            u64::from(binary_frame),
            config.trailer_seperation,
            ares,
        )
    {
        return AnimPlan::Deferred;
    }
    if interner.is_drop_zone_anim(config_handle, rules) {
        return AnimPlan::Deferred;
    }

    if anim.runtime.first_ai_guard {
        return AnimPlan::ClearFirstAiGuard;
    }
    if anim.runtime.delay_remaining != 0 {
        return if anim.runtime.delay_remaining == 1 {
            AnimPlan::Deferred
        } else {
            AnimPlan::DecrementDelay
        };
    }

    let current_frame = binary_frame as i32;
    let paused = anim.runtime.paused || anim.runtime.temporal_paused;
    let waits =
        paused || anim.runtime.rate_reload == 0 || !anim.runtime.frame_timer.expired(current_frame);
    if waits && !config.is_animated_tiberium {
        return AnimPlan::NoOp;
    }
    if pending_delete() {
        return AnimPlan::NoOp;
    }
    if config.is_animated_tiberium || config.is_veins {
        return AnimPlan::Deferred;
    }
    if waits {
        return AnimPlan::NoOp;
    }

    let mut runtime = anim.runtime.clone();
    runtime
        .frame_timer
        .start(current_frame, i32::from(runtime.rate_reload));
    runtime.current_frame = runtime.current_frame.wrapping_add(runtime.frame_step);
    // Bounce objects have already been deferred above.
    if deals_frame_damage(config, anim) || is_middle_frame(config, runtime.current_frame) {
        return AnimPlan::Deferred;
    }
    match advance_runtime_boundary(
        &mut runtime,
        anim.effective_end,
        anim.effective_loop_end,
        config,
    ) {
        AnimBoundary::Continue | AnimBoundary::Bounce => AnimPlan::UpdateRuntime(runtime),
        AnimBoundary::Loop if config.random_loop_delay.is_none() => {
            AnimPlan::UpdateRuntime(runtime)
        }
        AnimBoundary::Loop | AnimBoundary::Complete => AnimPlan::Deferred,
    }
}

/// Commit all pure Phase 4b anim updates in exact `anim_ids` order and return
/// the deferred Anim ids for serial `visit_anim`.
pub(crate) fn apply_pure_anim_batch(
    anims: &mut AnimStore,
    anim_ids: &[AnimId],
    plans: &[AnimPlan],
) -> Vec<AnimId> {
    let mut deferred = Vec::new();
    for (&id, plan) in anim_ids.iter().zip(plans) {
        match plan {
            AnimPlan::Deferred => deferred.push(id),
            AnimPlan::NoOp => {}
            _ => {
                if let Some(runtime) = anims.runtime_mut(id) {
                    plan.apply_clock(runtime);
                }
            }
        }
    }
    deferred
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
            Self::Deferred => unreachable!("deferred visits run in creation order"),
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
}

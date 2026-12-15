//! FootClass MoveSound latch, countdown and post-Process selection.
//! Native FootClass::AI 0x4DA80C / 0x4DAA01..0x4DAB3C; executable controls:
//! tools/spatial_oracle/fv_cell_attack/foot_move_sound.json.

use super::{SimSoundEvent, Simulation};
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;

/// Foot+0x53C and signed dword+0x540. The sound may have finished (or playback
/// may have been rejected) while the latch remains set. Device state must
/// never rewrite this state or decide whether simulation spends a Main draw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MoveSoundState {
    active: bool,
    countdown: i32,
}

impl MoveSoundState {
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_for_test(active: bool, countdown: i32) -> Self {
        Self { active, countdown }
    }

    pub fn is_active(self) -> bool {
        self.active
    }

    pub fn countdown(self) -> i32 {
        self.countdown
    }

    /// Update only the move-sound countdown when the sound remains active (or
    /// refreshes to 3 without starting a new sound).
    pub(crate) fn update_countdown(&mut self, countdown: i32) {
        self.countdown = countdown;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_raw_for_test(active: bool, countdown: i32) -> Self {
        Self { active, countdown }
    }
}

/// Pure parallel classification of one Foot's post-Process move-sound step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoveSoundPlan {
    /// Sound state and channels are unchanged.
    NoOp,
    /// Only the countdown field updates (no RNG draw or sound event).
    UpdateCountdown(i32),
    /// Starts or releases a sound (needs `main_rng` / `sound_events` in order).
    RunFull,
}

/// Read-only move-sound classifier reusing already-resolved `object` and
/// optional cached `moving_now`, returning `(plan, active_after)` where
/// `active_after` is the exact `MoveSoundState::is_active()` left after
/// applying `plan` or running `tick_move_sound_after_process`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_move_sound_with_facts(
    entity: &crate::sim::game_entity::GameEntity,
    body_facing: crate::sim::movement::FacingClass,
    state: MoveSoundState,
    body_frame_before_process: u32,
    body_frame_after_process: u32,
    cached_moving_now: Option<bool>,
    object: Option<&crate::rules::object_type::ObjectType>,
    speed_rules: crate::sim::movement::SpeedRules<'_>,
    binary_frame: u32,
    rules: &RuleSet,
) -> (MoveSoundPlan, bool) {
    if entity.category() == EntityCategory::Structure || entity.locomotor.is_none() {
        return (MoveSoundPlan::NoOp, state.active);
    }
    let changed_or_moving = body_frame_before_process != body_frame_after_process
        || cached_moving_now.unwrap_or_else(|| {
            crate::sim::movement::motion_query::is_moving_now(
                entity,
                body_facing,
                speed_rules,
                binary_frame,
            )
        });
    let falling_or_crashing = entity.is_falling_down() || entity.crash.is_crashing();
    let magnetron_held =
        rules.lifts_magnetron_victim_unpowered() && entity.lift().source().is_some();
    if changed_or_moving && !falling_or_crashing && !magnetron_held {
        if !state.active {
            let has_sounds = object.is_some_and(|object| !object.move_sound.is_empty());
            if has_sounds {
                return (MoveSoundPlan::RunFull, true);
            }
        }
        let plan = if state.countdown != 3 {
            MoveSoundPlan::UpdateCountdown(3)
        } else {
            MoveSoundPlan::NoOp
        };
        (plan, state.active)
    } else if state.active {
        if state.countdown == 0 || falling_or_crashing {
            (MoveSoundPlan::RunFull, false)
        } else {
            (
                MoveSoundPlan::UpdateCountdown(state.countdown.wrapping_sub(1)),
                true,
            )
        }
    } else {
        (MoveSoundPlan::NoOp, false)
    }
}

impl Simulation {
    /// The before value is the same Foot+538 captured before Process, not
    /// position, facing or a locomotor cursor. The short-circuit changed arm
    /// does not ask IsMovingNow again. Stock idle SQD changes every four
    /// frames, refreshing countdown 3 before lapse, and plays one one-shot.
    ///
    /// RESIDUAL: 0x4DAA4A..0x4DAA62 suppresses a qualifying sound for a nonnull
    /// DirectRocker reciprocal Techno+2A8 link when Type+692 Pushy is set.
    /// The type reader exists, but the reciprocal link mechanism is absent.
    /// Ordinary unlinked SQD is covered; linked actors can retain/start a
    /// sound and spend a Main draw wrongly.
    /// Held locomotor routes retain their existing moving-now/cadence limits.
    /// The Main stream and the sound channel are written only by a draw or
    /// an event (`util::forked`).
    pub fn tick_move_sound_after_process(
        interner: &StringInterner,
        session: &ScenarioSession,
        main_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        houses: &Houses,
        stable_id: u64,
        body_frame_before_process: u32,
        rules: &RuleSet,
    ) {
        let Some((slot, entity)) = substrate.entities.get_in_hot_slot(stable_id) else {
            return;
        };
        if entity.category() == EntityCategory::Structure || entity.locomotor.is_none() {
            return;
        }
        let changed_or_moving = body_frame_before_process
            != substrate.entities.body_frame_counter_at(slot).get()
            || crate::sim::movement::motion_query::is_moving_now(
                entity,
                substrate.entities.body_facing_at(slot),
                crate::sim::movement::SpeedRules::new(rules, interner, houses),
                session.binary_frame(),
            );
        // Native +8D/+425. A retained parachute object alone is not this gate.
        let falling_or_crashing = entity.is_falling_down() || entity.crash.is_crashing();
        let state = substrate.entities.move_sound_at(slot);
        // NPatch (NPExt bug-fix changelog item 19, issue #2956): a unit the
        // Magnetron lifts is not self-propelled — held locomotion plays no
        // move sounds. Native `FootClass::AI @ 0x004DA530` reads no lift
        // field and plays the victim's own move-sound tail. The skip also
        // skips that tail's Main RNG draw (`0x004DAACB`).
        let magnetron_held =
            rules.lifts_magnetron_victim_unpowered() && entity.lift().source().is_some();
        if changed_or_moving && !falling_or_crashing && !magnetron_held {
            let sounds = interner
                .object_type(entity.type_ref(), rules)
                .map_or(&[][..], |object| object.move_sound.as_slice());
            let mut started = false;
            if !state.active && !sounds.is_empty() {
                let world = Self::movement_sound_world(entity);
                // 0x4DAA91 hard-stops any prior sound on the shared Foot handle,
                // then 0x4DAACB draws Main once even for a singleton vector.
                sound_events.emit(SimSoundEvent::AnimationStopped {
                    anim_id: stable_id,
                    stop_sound_id: None,
                    world,
                });
                let index = main_rng.next_u32() as usize % sounds.len();
                sound_events.emit(SimSoundEvent::AnimationStarted {
                    anim_id: stable_id,
                    sound_id: rules.sound_name(&sounds[index]),
                    world,
                });
                // 0x4DAAE7 does not depend on PlayAt's device/admission result.
                started = true;
            }
            // 0x4DAA87 reaches this even when the configured vector is empty.
            // A sound already running with a full countdown keeps both.
            if started || state.countdown != 3 {
                let move_sound = substrate.entities.move_sound_mut(stable_id).unwrap();
                move_sound.active = state.active || started;
                move_sound.countdown = 3;
            }
        } else if state.active {
            let move_sound = substrate.entities.move_sound_mut(stable_id).unwrap();
            if state.countdown == 0 || falling_or_crashing {
                // 0x4DAB2B Release (0x406060) lets a one-shot play out. It is distinct
                // from the Stop405D40 before a new selection and Limbo405FD0.
                sound_events.emit(SimSoundEvent::ObjectSoundReleased { owner: stable_id });
                *move_sound = MoveSoundState::default();
            } else {
                move_sound.countdown = state.countdown.wrapping_sub(1);
            }
        }
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// FootClass::Load 0x4DB60D..0x4DB624 reconstructs the handle and clears both fields
    /// of logical sound state, regardless of sinking/crash state. The next
    /// ordinary paid Foot visit may start a new sound and spends its own draw.
    pub(crate) fn restore_move_sound_state_after_load(&mut self, id: u64) {
        if self
            .entities
            .category_of(id)
            .is_some_and(|category| category != EntityCategory::Structure)
            && let Some(move_sound) = self.entities.move_sound_mut(id)
        {
            *move_sound = MoveSoundState::default();
        }
    }
}

//! Animation and move sounds read a single sample of the finished step.
//! A loop follows body-frame changes too, including a stationary idle cycle.

use super::{SimSoundEvent, Simulation};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::{SpeedRules, motion_query};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;

pub use vera20k_sim_world::sim::world::move_sound_state::MoveSoundState;

/// Pure parallel classification of one Foot's post-Process move-sound step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoveSoundPlan {
    /// Sound state and channels are unchanged.
    NoOp,
    /// Only the countdown field updates (no RNG draw or sound event).
    UpdateCountdown(i32),
    /// Deliver these edges in actor order. Only a start draws a sound.
    Start,
    Release,
}

/// The actor's motion effects. No plan means it did not survive the step.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PostMovePlan {
    pub(crate) body_frame_due: bool,
    pub(crate) move_sound: MoveSoundPlan,
}

impl PostMovePlan {
    pub(crate) const STILL: Self = Self {
        body_frame_due: false,
        move_sound: MoveSoundPlan::NoOp,
    };

    /// Both the ordered visit and the worker decide these effects here.
    /// The firing pass also needs the loop state the decision will leave.
    pub(crate) fn read(
        entities: &EntityStore,
        slot: EntitySlot,
        entity: &GameEntity,
        object: Option<&ObjectType>,
        speed: SpeedRules<'_>,
        rules: &RuleSet,
        terrain: Option<&ResolvedTerrainGrid>,
        frame: u32,
        admitted: bool,
        body_before: Option<u32>,
    ) -> (Self, bool) {
        let state = entities.move_sound_at(slot);
        if entity.category().is_structure() || entity.locomotor.is_none() {
            return (Self::STILL, state.is_active());
        }
        let moving =
            motion_query::is_moving_now(entity, entities.body_facing_at(slot), speed, frame);
        let body_frame_due = admitted
            && object.is_some_and(|object| {
                crate::sim::animation::foot_body_frame_due(
                    entity,
                    entities.status_at(slot),
                    entities.is_falling_down_at(slot),
                    entities.attack_target_at(slot).target().is_some(),
                    moving,
                    crate::sim::animation::FootBodyCadence {
                        walk_rate: object.walk_rate,
                        idle_rate: object.idle_rate,
                    },
                    object.hover_attack,
                    object.deploy_to_land,
                    if rules.ares() {
                        object.techno_combat().movement().air_rate()
                    } else {
                        0
                    },
                    terrain,
                    frame,
                )
            });
        // The ordered locomotor may itself have advanced the counter.
        // On workers only this decision advances it.
        let advanced = body_before.map_or(body_frame_due, |before| {
            entities
                .body_frame_counter_at(slot)
                .get()
                .wrapping_add(u32::from(body_frame_due))
                != before
        });
        let (move_sound, active) = plan_move_sound(
            state,
            entity,
            object,
            moving || advanced,
            rules,
            entities.is_falling_down_at(slot),
        );
        (
            Self {
                body_frame_due,
                move_sound,
            },
            active,
        )
    }
}

fn plan_move_sound(
    state: MoveSoundState,
    entity: &GameEntity,
    object: Option<&ObjectType>,
    changed_or_moving: bool,
    rules: &RuleSet,
    falling: bool,
) -> (MoveSoundPlan, bool) {
    let falling_or_crashing = falling || entity.crash.is_crashing();
    // The unpowered-victim fix also suppresses the sound selection draw.
    let magnetron_held =
        rules.lifts_magnetron_victim_unpowered() && entity.lift().source().is_some();
    if changed_or_moving && !falling_or_crashing && !magnetron_held {
        if !state.is_active() {
            let has_sounds = object.is_some_and(|object| !object.move_sound.is_empty());
            if has_sounds {
                return (MoveSoundPlan::Start, true);
            }
        }
        let plan = if state.countdown() != 3 {
            MoveSoundPlan::UpdateCountdown(3)
        } else {
            MoveSoundPlan::NoOp
        };
        (plan, state.is_active())
    } else if state.is_active() {
        if state.countdown() == 0 || falling_or_crashing {
            (MoveSoundPlan::Release, false)
        } else {
            (
                MoveSoundPlan::UpdateCountdown(state.countdown().wrapping_sub(1)),
                true,
            )
        }
    } else {
        (MoveSoundPlan::NoOp, false)
    }
}

impl Simulation {
    /// Apply the step before sinking, scatter and passenger callbacks.
    /// A reciprocal rocker link for Pushy units is still unrepresented.
    pub fn tick_after_motion(
        interner: &StringInterner,
        session: &ScenarioSession,
        main_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        houses: &Houses,
        stable_id: u64,
        body_frame_before_process: u32,
        admitted: bool,
        terrain: Option<&ResolvedTerrainGrid>,
        rules: &RuleSet,
    ) {
        let Some((slot, entity)) = substrate.entities.get_in_hot_slot(stable_id) else {
            return;
        };
        let (plan, _) = PostMovePlan::read(
            &substrate.entities,
            slot,
            entity,
            interner.object_type(entity.type_ref(), rules),
            SpeedRules::new(rules, interner, houses),
            rules,
            terrain,
            session.binary_frame(),
            admitted,
            Some(body_frame_before_process),
        );
        if plan.body_frame_due
            && let Some(counter) = substrate.entities.body_frame_counter_mut(stable_id)
        {
            crate::sim::animation::tick_foot_body_frame_counter(counter, true);
        }
        plan.move_sound.apply(
            interner,
            main_rng,
            substrate,
            sound_events,
            stable_id,
            rules,
        );
    }
}

impl MoveSoundPlan {
    /// Apply the decision once. Movement and animation have already
    /// resolved whether the body advanced, even on a counter wrap.
    pub(crate) fn apply(
        self,
        interner: &StringInterner,
        main_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        stable_id: u64,
        rules: &RuleSet,
    ) {
        let entities = &mut substrate.entities;
        match self {
            Self::NoOp => {}
            Self::UpdateCountdown(count) => {
                if let Some(state) = entities.move_sound_mut(stable_id) {
                    state.update_countdown(count);
                }
            }
            Self::Release => {
                if let Some(state) = entities.move_sound_mut(stable_id) {
                    sound_events.emit(SimSoundEvent::ObjectSoundReleased { owner: stable_id });
                    *state = MoveSoundState::default();
                }
            }
            Self::Start => {
                let Some(entity) = entities.get(stable_id) else {
                    return;
                };
                let Some(sounds) = interner
                    .object_type(entity.type_ref(), rules)
                    .map(|obj| obj.move_sound.as_slice())
                    .filter(|list| !list.is_empty())
                else {
                    return;
                };
                let world = Simulation::movement_sound_world(entity);
                // Stop the previous sound first. Even a single choice draws once.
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
                *entities.move_sound_mut(stable_id).expect("live mover") =
                    MoveSoundState::started();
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
            .is_some_and(|category| !category.is_structure())
            && let Some(move_sound) = self.entities.move_sound_mut(id)
        {
            *move_sound = MoveSoundState::default();
        }
    }
}

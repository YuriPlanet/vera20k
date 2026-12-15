//! Gattling weapon stages: how the Gattling Tank (`[YTNK]`) and the Gattling
//! Cannon (`[YAGGUN]`) spin up while they fight and wind down when they stop.
//!
//! Native state, on every TechnoClass: `+0x140` CurrentGattlingStage, `+0x144`
//! GattlingValue and `+0x4B8`, the report latch. The constructor zeroes all
//! three (`0x006F2BD0`, `0x006F2BD6`, `0x006F30E2`). The bodies are
//! `TechnoClass::IncreaseGattlingStage @ 0x0070DE70` and
//! `TechnoClass::UpdateGattlingStage @ 0x0070E000`; the accessors `SetStage
//! @ 0x0070DDD0`, `SetValue @ 0x0070DE00` and `DecreaseValue @ 0x0070DE40`.
//! The tables are the type's (`rules::gattling_type`). The stage picks the
//! weapon pair in `What_Weapon_Should_I_Use @ 0x006F3330` arm H
//! (`combat_weapon`): `2s`, or `2s + 1` at a high flier when slot 1 is AA; the
//! reload follows the picked weapon's ROF.
//!
//! A charge adds `RateUp * ticks` while the value is under the cap (the last
//! stage's threshold), then steps the stage up once when the value it started
//! from had reached the next stage's threshold. A decay subtracts
//! `RateDown * ticks` (zero when the result is negative or the step is zero)
//! and steps down once when the value fell under the current stage's
//! threshold.
//!
//! The report: while the latch is clear, a charge plays the stage ground
//! weapon's `Report=` loop on the techno's `+0x4A4` handle, one `g_MainRng`
//! draw picking the item (`0x0070DFC1`), and sets the latch. A stage-up
//! hard-stops the loop (`VocHandle::StopAndClear @ 0x00405D40`) and clears the
//! latch, so the next loop starts in the same call; every decay releases it
//! (`SoundEvent::Release @ 0x00406060`, the loop plays out its `decay` tail)
//! and clears the latch. The process Main draw precedes `VocClass::PlayAt`'s
//! sound-enabled test, whatever the settings. Main is outside Scenario/hash/save. A gattling
//! type plays no per-shot report (`TechnoClass::Fire`, `0x006FF349`).
//!
//! The dead latch `+0x4D4` is only ever written 0 in YR (`0x006F30EE`,
//! `0x006F6C87`, `0x0070C225`, `0x0070DF0E`, `0x0070E08B`, `0x0070E10B`), so the
//! arm of UpdateGattlingStage that reads it can only take its quiet exit; it
//! is not modelled. The second handle the bodies stop (`+0x4C0`, at
//! `0x0070DF07` and on a stage-down) is not modelled either: nothing in these
//! bodies starts a sound on it.
//!
//! Callers ported here:
//! - the unit's per-frame firing update (`0x00736DF0`, called from
//!   `UnitClass::AI @ 0x007365E1` every frame its AI reaches that point):
//!   [`unit_fire_tail`];
//! - the building's missions (`world::techno_ai::building_missions`):
//!   Mission_Attack's charges (`0x0044B1C6`, `0x0044B21D`, `0x0044B6EF`) and
//!   decays (`0x0044B12C`, `0x0044B26C`, `0x0044B2AC`), and Mission_Guard's
//!   decay (`0x004496DA`), each by the mission's `+0xC4` tick count;
//! - BuildingClass::Update's idle decay ([`GattlingState::idle_decay`],
//!   `0x0043FEE9..0x0043FF67`);
//! - TemporalClass::InitiateWarp's decay of its victim (`0x0071B10B`, one
//!   tick, gattling types only);
//! - Unit and Infantry PerCellProcess's entry reset (`0x0073A6FC..0x0073A70F`,
//!   `0x0051A40E..0x0051A41C`): `+0xC4 = 0`, `SetValue(0)`, `SetStage(0)`;
//! - TechnoClass::Limbo's latch clear and release (`0x006F6C6B`, `0x006F6C76`).
//!
//! RESIDUAL: the unit update's vt+0x4E4 return (`0x00736D50`: codes 0 and 2
//! queue Unload and return before the tail) is not ported. It answers true
//! only for `DeployToFire=` types and for computer-owned units whose
//! `DeploysInto=` building sets `+0x16C4`; no retail gattling type is either.
//!
//! Evidence: `tools/spatial_oracle/gattling_stage.py` runs the original
//! bodies and accessors (68 histories, 3,586 calls); `gattling_unit_fire.py`
//! the unit's firing update `0x00736DF0` with its leaf calls stubbed (not
//! `UnitClass::AI`). `gattling_tests` replays both (54 of the 64 update rows;
//! the rest are unrepresentable codes and the vt+0x4E4 return).
//! `building_gattling.py` runs the building callers natively
//! (`world::techno_ai::building_gattling_tests`).

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::gattling_type::GattlingStages;
use crate::sim::combat::fire_error::FireError;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::client_world;

pub use vera20k_sim_world::sim::combat::gattling_state::{
    GattlingState, Increase, Report, TurretAnimCounter,
};

/// The stage call the unit's per-frame firing update makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StageCall {
    Increase,
    Update,
}

/// What the unit's per-frame firing update (`0x00736DF0`) found ahead of its
/// gattling tail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitFireOutcome {
    /// No target (`+0x2B4`), or `GetWeapon(0)` names no WeaponType: the
    /// early arm, `UpdateGattlingStage(1)` at `0x00737116`.
    NoTarget,
    /// GetFireError's code, after the switch at `0x00737148`.
    Code(FireError),
}

/// The tail at `0x00737063`: a unit that is firing, facing, reloading or
/// rotating charges (`0x0073708A`); any other code, or no target, decays
/// (`0x007370A9`, `0x00737116`). Gattling types only.
pub(crate) fn unit_fire_tail(outcome: UnitFireOutcome) -> StageCall {
    match outcome {
        UnitFireOutcome::Code(
            FireError::Ok | FireError::Facing | FireError::Rearm | FireError::Rotating,
        ) => StageCall::Increase,
        UnitFireOutcome::Code(_) | UnitFireOutcome::NoTarget => StageCall::Update,
    }
}



/// Whether the unit update advances `+0x148`, the turret animation counter
/// (`0x007370D5`, `0x007370F2`, `0x0073713A`): a gattling type while its
/// value is positive after the tail, any other type on OK and REARM.
pub(crate) fn unit_turret_anim_advances(
    is_gattling: bool,
    outcome: UnitFireOutcome,
    value_after: i32,
) -> bool {
    if is_gattling {
        value_after > 0
    } else {
        matches!(
            outcome,
            UnitFireOutcome::Code(FireError::Ok | FireError::Rearm)
        )
    }
}

/// `TechnoClass::IsElite @ 0x00750010`, which picks the elite thresholds.
pub(crate) fn is_elite(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity.veterancy.rank_kind() == crate::sim::combat::veterancy::VeterancyRank::Elite
}

/// The loop-handle owner of a techno's gattling report (`TechnoClass+0x4A4`):
/// a tag bit keeps it apart from the object's own sound handles and every
/// other owner key.
const GATTLING_SOUND_TAG: u64 = 1 << 61;

pub const fn gattling_sound_owner(techno: u64) -> u64 {
    techno | GATTLING_SOUND_TAG
}

/// The techno whose +4A4 handle this owner names. Its AI owns positional
/// updates, so the client must not re-drive it again at the frame tail.
pub const fn gattling_sound_techno(owner: u64) -> Option<u64> {
    if owner & GATTLING_SOUND_TAG != 0 {
        Some(owner & !GATTLING_SOUND_TAG)
    } else {
        None
    }
}

impl crate::sim::world::Simulation {
    /// The tail of the unit's per-frame firing update: the gattling call
    /// (`0x00737063`, or `0x00737116` with no target) and the `+0x148` count.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unit_fire_update_tail(
        &mut self,
        id: u64,
        outcome: UnitFireOutcome,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        unit_fire_update_tail(
            &mut self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.main_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.super_weapons,
            id,
            outcome,
            rules,
            effects,
        )
    }
}

/// The tail of the unit's per-frame firing update: the gattling call
/// (`0x00737063`, or `0x00737116` with no target) and the `+0x148` count.
pub(crate) fn unit_fire_update_tail(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    outcome: UnitFireOutcome,
    rules: &crate::rules::ruleset::RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    let Some((is_gattling, slot0)) = entities.get(id).and_then(|entity| {
        let obj = interner.object_type(entity.type_ref(), rules)?;
        Some((
            obj.is_gattling,
            crate::sim::combat::combat_weapon::weapon_for_index(obj, entity.veterancy.rank(), 0)
                .and_then(|record| record.weapon_id)
                .is_some(),
        ))
    }) else {
        return;
    };
    // No WeaponType in slot 0 takes the no-target arm whatever the unit
    // holds (`0x00736E0C`).
    let outcome = if slot0 {
        outcome
    } else {
        UnitFireOutcome::NoTarget
    };
    if is_gattling {
        match unit_fire_tail(outcome) {
            StageCall::Increase => gattling_increase(
                entities,
                interner,
                session,
                main_rng,
                fog,
                alliances,
                sounds,
                houses,
                terrain,
                super_weapons,
                id,
                rules,
                1,
                effects,
            ),
            StageCall::Update => gattling_update(
                entities,
                interner,
                session,
                fog,
                alliances,
                sounds,
                houses,
                terrain,
                super_weapons,
                id,
                rules,
                1,
                effects,
            ),
        }
    }
    if entities.get(id).is_some_and(|entity| {
        unit_turret_anim_advances(is_gattling, outcome, entity.gattling.value())
    }) && let Some(counter) = entities.turret_anim_frame_mut(id)
    {
        counter.advance();
    }
}

/// [`unit_fire_update_tail`] worked out ahead from the unit as it stands
/// ([`plan_unit_fire_tail`]), for a commit that makes its writes beside
/// other objects' and then plays its sound calls in candidate order
/// ([`play_planned_tail_sound`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TailPlan {
    /// What the firing update found ahead of the tail, as the serial tail
    /// takes it.
    pub(crate) outcome: UnitFireOutcome,
    /// The tail makes a stage call, whose write hands the unit out.
    pub(crate) stage_call: bool,
    /// The state the stage call leaves, when it differs from the state
    /// before; an unchanged state is not written again.
    pub(crate) write: Option<GattlingState>,
    /// The tail advances the turret animation counter.
    pub(crate) advance_turret: bool,
    /// The stage call's sound calls.
    pub(crate) sound: TailSound,
}

/// The sound calls of a planned tail's stage call, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TailSound {
    /// No stage call.
    Silent,
    /// A wind-down, which releases the loop whether or not one plays.
    Release,
    /// A charge: `stops` hard stops of the loop, then any new report.
    Charge {
        stops: u8,
        report: Option<TailReport>,
    },
}

/// A charge's new report: a draw on Main picks the item of the stage
/// weapon's `Report=` list, and the loop starts where the unit stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TailReport {
    handle: crate::rules::ruleset::TypeHandle,
    rank: u16,
    weapon_index: i32,
    /// The list's length, which the draw is taken modulo.
    count: u32,
    world: crate::sim::anim_class::AnimWorldCoord,
}

impl TailReport {
    /// The `Report=` item the pick names, as the serial tail reads it.
    fn sound<'r>(&self, rules: &'r crate::rules::ruleset::RuleSet, item: u32) -> Option<&'r str> {
        crate::sim::combat::combat_weapon::weapon_for_index(
            rules.object_by_handle(self.handle),
            self.rank,
            self.weapon_index,
        )
        .filter(|record| record.weapon_id.is_some())
        .and_then(|record| record.weapon(rules))
        .and_then(|weapon| weapon.report_item(item as usize))
    }
}

/// [`unit_fire_update_tail`]'s effects, worked out from `entity` without
/// writing anything: the type the tail looks up, its slot-0 rule, the stage
/// call on a copy of the state, the turret counter's advance by the value
/// that call leaves, and the sound calls with any report's item list. The
/// tail reads only the unit's type, rank, Gattling state and position,
/// which nothing between a Phase 3 plan and its commit writes; the report's
/// draw on Main stays with the replay, which makes it in candidate order.
pub(crate) fn plan_unit_fire_tail(
    interner: &StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    outcome: UnitFireOutcome,
) -> TailPlan {
    let Some(handle) = interner.type_handle(entity.type_ref(), rules) else {
        return TailPlan {
            outcome,
            stage_call: false,
            write: None,
            advance_turret: false,
            sound: TailSound::Silent,
        };
    };
    let obj = rules.object_by_handle(handle);
    let rank = entity.veterancy.rank();
    let slot0 = crate::sim::combat::combat_weapon::weapon_for_index(obj, rank, 0)
        .and_then(|record| record.weapon_id)
        .is_some();
    let tail_outcome = if slot0 {
        outcome
    } else {
        UnitFireOutcome::NoTarget
    };
    let before = *entity.gattling;
    let mut state = before;
    let sound = if !obj.is_gattling {
        TailSound::Silent
    } else {
        let elite = is_elite(entity);
        match unit_fire_tail(tail_outcome) {
            StageCall::Update => {
                state.update(&obj.gattling_stages, elite, 1, || {});
                TailSound::Release
            }
            StageCall::Increase => {
                // None for no record or one with no weapon named, as the
                // serial tail answers.
                let report_count = |index: i32| {
                    crate::sim::combat::combat_weapon::weapon_for_index(obj, rank, index)
                        .filter(|record| record.weapon_id.is_some())
                        .map(|record| record.weapon(rules).map_or(0, |weapon| weapon.report_count()))
                };
                let ares_cycle = rules.ares().then(|| obj.techno_combat().gattling_cyclic());
                let mut stops = 0u8;
                let charge = state.increase(
                    &obj.gattling_stages,
                    elite,
                    1,
                    ares_cycle,
                    &report_count,
                    || stops += 1,
                    || 0,
                );
                let report = charge.report.map(|report| TailReport {
                    handle,
                    rank,
                    weapon_index: report.weapon_index,
                    count: report_count(report.weapon_index)
                        .and_then(|count| u32::try_from(count).ok())
                        .unwrap_or(0),
                    world: crate::sim::world::Simulation::movement_sound_world(entity),
                });
                TailSound::Charge { stops, report }
            }
        }
    };
    TailPlan {
        outcome,
        stage_call: obj.is_gattling,
        write: (state != before).then_some(state),
        advance_turret: unit_turret_anim_advances(obj.is_gattling, tail_outcome, state.value()),
        sound,
    }
}

/// A planned tail's sound calls ([`TailPlan::sound`]), once the commit has
/// stored its state: each hard stop or the release, then any report's pick
/// by a draw on Main and its loop, in the serial tail's order, with `flush`
/// after each call as the serial tail flushes. The draw is made whether or
/// not the pick names a sound, as the serial charge draws.
pub(crate) fn play_planned_tail_sound(
    main_rng: &mut SimRng,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    sound: TailSound,
    mut flush: impl FnMut(&FrameChannel<crate::sim::world::SimSoundEvent>),
) {
    let owner = gattling_sound_owner(id);
    match sound {
        TailSound::Silent => {}
        TailSound::Release => {
            sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopRelease { owner });
            flush(&*sounds);
        }
        TailSound::Charge { stops, report } => {
            for _ in 0..stops {
                sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopStop { owner });
                flush(&*sounds);
            }
            if let Some(report) = report
                && let Some(name) = main_rng
                    .next_u32()
                    .checked_rem(report.count)
                    .and_then(|item| report.sound(rules, item))
            {
                sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoop {
                    owner,
                    sound_id: rules.sound_name(name),
                    world: report.world,
                });
                flush(&*sounds);
            }
        }
    }
}

impl crate::sim::world::Simulation {
    /// `IncreaseGattlingStage(ticks)` on one techno, with its report.
    #[cfg(any(test, feature = "test-support"))]
    pub fn gattling_increase(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        ticks: i32,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        gattling_increase(
            &mut self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.main_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.super_weapons,
            id,
            rules,
            ticks,
            frame_effects,
        )
    }
}

/// `IncreaseGattlingStage(ticks)` on one techno, with its report.
pub(crate) fn gattling_increase(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    ticks: i32,
    frame_effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let veterancy = entity.veterancy.rank();
    let elite = is_elite(entity);
    let world = crate::sim::world::Simulation::movement_sound_world(entity);
    let mut state = *entity.gattling;
    // None for no record or one with no weapon named; Some(None) for a
    // name the rules do not hold.
    let weapon = |index: i32| {
        crate::sim::combat::combat_weapon::weapon_for_index(obj, veterancy, index)
            .filter(|record| record.weapon_id.is_some())
            .map(|record| record.weapon(rules))
    };
    let owner = gattling_sound_owner(id);
    let ares_cycle = rules.ares().then(|| obj.techno_combat().gattling_cyclic());
    let effects = state.increase(
        &obj.gattling_stages,
        elite,
        ticks,
        ares_cycle,
        |index| weapon(index).map(|weapon| weapon.map_or(0, |weapon| weapon.report_count())),
        || {
            // Native70DF74 and70DF9C finish Stop405D40, including the
            // driver endpoint and handle clear, before Report's65C780.
            // Source: tools/input_oracle/gattling_loop.json.
            sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopStop { owner });
            frame_effects.flush_sound(
                || {
                    client_world(
                        session,
                        interner,
                        houses,
                        alliances,
                        fog,
                        terrain,
                        &*entities,
                        &*sounds,
                        super_weapons,
                    )
                },
                rules,
            );
        },
        || main_rng.next_u32(),
    );
    if let Some(entity) = entities.get_mut(id) {
        entity.gattling = crate::util::sparse::Sparse::from_value(state);
    }
    if let Some(report) = effects.report
        && let Some(sound) = weapon(report.weapon_index)
            .flatten()
            .and_then(|weapon| weapon.report_item(report.item as usize))
    {
        sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoop {
            owner,
            sound_id: rules.sound_name(sound),
            world,
        });
        frame_effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

impl crate::sim::world::Simulation {
    /// `UpdateGattlingStage(ticks)` on one techno.
    #[cfg(any(test, feature = "test-support"))]
    pub fn gattling_update(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        ticks: i32,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        gattling_update(
            &mut self.substrate.entities,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.super_weapons,
            id,
            rules,
            ticks,
            frame_effects,
        )
    }
}

/// `UpdateGattlingStage(ticks)` on one techno.
pub(crate) fn gattling_update(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    ticks: i32,
    frame_effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let elite = is_elite(entity);
    let mut state = *entity.gattling;
    state.update(&obj.gattling_stages, elite, ticks, || {
        // Update70E013 reaches Release406060 before latch/value writes,
        // including an already cleared handle. The sound owner validates
        // Type0/stale handles. Source: gattling_loop.json's Unit release.
        sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopRelease {
            owner: gattling_sound_owner(id),
        });
        frame_effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    });
    if let Some(entity) = entities.get_mut(id) {
        entity.gattling = crate::util::sparse::Sparse::from_value(state);
    }
}

/// NPatch (NPExt item 73, #2970): a sold gattling must not keep its
/// `Report=` loop through the sale stages. Releases the same handle the
/// limbo visit would, at the sale order instead of stage 2.
pub(crate) fn gattling_stop_sale_loop(
    entities: &mut EntityStore,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    id: u64,
) {
    let Some(mut state) = entities.get(id).map(|entity| *entity.gattling) else {
        return;
    };
    if !state.report_latched() {
        return;
    }
    state.limbo(|| {
        sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopRelease {
            owner: gattling_sound_owner(id),
        });
    });
    if let Some(entity) = entities.get_mut(id) {
        entity.gattling = crate::util::sparse::Sparse::from_value(state);
    }
}

/// TechnoClass::Limbo's `+0x4A4` release and latch clear.
pub(crate) fn gattling_limbo(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    mut context: crate::sim::world::UninitContext<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let mut state = *entity.gattling;
    state.limbo(|| {
        // TechnoLimbo6F6C6B releases4A4 before6F6C76 clears the latch.
        // Nested cleanup retains the frame rules even when it needs none.
        sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopRelease {
            owner: gattling_sound_owner(id),
        });
        let rules = context.rules();
        context.effects().flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    });
    if let Some(entity) = entities.get_mut(id) {
        entity.gattling = crate::util::sparse::Sparse::from_value(state);
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "gattling_tests.rs"]
mod tests;

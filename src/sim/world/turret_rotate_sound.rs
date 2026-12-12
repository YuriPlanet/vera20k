//! Building turret rotation sound: the sustained positional loop a `Turret=yes`
//! building plays while its turret is turning.
//!
//! All of the state is TechnoClass's: `+0x4A0` the rotation sample, `+0x49C`
//! the loop latch and `+0x488` the loop's `VocHandle`; the cue
//! (`TurretRotateSound=`) is the type's `VocClass` index at `+0x560`.
//!
//! Addresses in this module are for the historical reference/Steam code layout.
//! The corpus sidecar records the actual executed binary and entry points.
//!
//! Per frame, for a type whose `Turret` byte (`+0xCA1`) is set:
//! - `BuildingClass::Update @ 0x0043FB20` stores `FacingClass::Is_Rotating @
//!   0x004C9480` of the building's own turret facing (`+0x388`) into `+0x4A0`
//!   (`0x0043FCC7..0x0043FCF9`), or zero for a type without the byte. The
//!   sample is taken **before** `TemporalClass::Update` and before the
//!   `TechnoClass::AI_Update @ 0x006F9E50` call at `0x0043FE56`, so it is the
//!   state left by the previous frame's own aim.
//! - `TechnoClass::AI_Update`, `0x006F9FA9..0x006FA04F`, then:
//!   - sample nonzero and the latch set → `VocHandle::StopAndClear @
//!     0x00405D40` on `+0x488`, `VocClass::PlayAt @ 0x007509E0` of
//!     `Type+0x560` at the object's own `Location` (`+0x9C`) on that handle,
//!     then the latch is cleared;
//!   - sample zero → `SoundEvent::Release @ 0x00406060` on `+0x488`, then the
//!     latch is set;
//!   - every visit ends by re-driving the handle's coordinate (`0x006FA04F`).
//!
//! After a reached turret-control visit, the latch is the inverse of that
//! visit's sample. An armed rotating visit requests playback and clears the
//! latch even if playback is refused. Constructor, Unlimbo and Limbo arm it;
//! Load retains it without restoring a playing source. Releasing an already
//! empty handle is omitted. Current facing cannot reconstruct this control
//! history, so the bit is retained rather than recomputed.
//!
//! VERA runs this state machine for structures only. A `Turret=` Unit also
//! writes `+0x4A0`: `UnitClass::Facing_Update` stores its `+0x3A0` facing's
//! `Is_Rotating` there (`0x00736BE9..0x00736C03`). RESIDUAL, dormant: no stock
//! Unit sets `TurretRotateSound=` (only GTGCAN and CAEAST02 do), so no Unit
//! plays the sound. Non-building execution has not been compared against
//! native.
//!
//! Evidence: instruction-level reading of `gamemd.exe` (`BuildingClass::Update`,
//! `TechnoClass::AI_Update`, `FacingClass::Is_Rotating`, `TechnoClass::Limbo`'s
//! `+0x488` release, the `TurretRotateSound` reader) plus both stock values
//! through the production rules owner. Sampling, control and Limbo addresses
//! were also checked against the supported Steam executable; this is static
//! instruction evidence. The bounded Steam comparison executes Building
//! sampling, Techno control and Limbo sound cleanup with the audio device
//! disabled. Rust consumes that native
//! corpus in `turret_rotate_sound_tests`; accepted playback, audio RNG,
//! attack/decay timing and whole native Load are outside its coverage.
//! `tools/spatial_oracle/turret_rotate_sound.py` regenerates the corpus using
//! the selected supported executable, with identity and limits in its sidecar.
//!
//! The handle itself is the app/audio owner's, keyed by
//! [`turret_rotate_sound_owner`]. VERA publishes the stop and the start on the
//! ordered `sound_events` channel. The calling `techno_common_steps` then
//! delivers the native `0x006FA04F` position update through the synchronous
//! client boundary, before promotion, mission work or a later fatal receiver.
//! Each published Stop/Play/Release reaches `FrameEffects::flush_sound` before
//! the latch write and later object work. This preserves request ordering;
//! it does not establish native parity for accepted sources or their RNG draws.
//! Load reconstructs the external handle and retains the saved latch: an
//! interrupted rotation stays silent until its idle visit re-arms the latch.

use super::{FrameEffects, SimSoundEvent, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;

/// The loop-handle owner of a techno's turret rotation sound
/// (`TechnoClass+0x488`). A tag bit keeps it apart from the object's own sound
/// handle (`FootClass+0x544`, keyed by the bare object id), from
/// [`crate::sim::combat::gattling`]'s `+0x4A4` report loop and from
/// [`crate::sim::bomb::ticking_sound_owner`]'s `+0x3C` tick: the app re-drive
/// asks [`crate::sim::world::Simulation::looping_sound_owner_coord`] which
/// family an owner belongs to, and any shared bit would resolve the wrong one.
const TURRET_ROTATE_SOUND_TAG: u64 = 1 << 60;

pub(crate) const fn turret_rotate_sound_owner(techno: u64) -> u64 {
    techno | TURRET_ROTATE_SOUND_TAG
}

/// The techno whose +488 loop this owner names. Its reached AI visit owns
/// position updates, so the client must omit its frame-tail poll.
pub const fn turret_rotate_sound_techno(owner: u64) -> Option<u64> {
    if owner & TURRET_ROTATE_SOUND_TAG != 0 {
        Some(owner & !TURRET_ROTATE_SOUND_TAG)
    } else {
        None
    }
}

/// The loop latch, `TechnoClass+0x49C`. It holds the inverse of the last
/// reached turret-control visit's sample (`+0x4A0`), except when
/// constructor/Unlimbo/Limbo initialization arms it. It is armed when the next
/// rotating visit must request a loop. It tracks the rotation edge even when
/// the cue is absent or inaudible, and Load retains it while reconstructing
/// the external handle. `TechnoClass::Unlimbo`'s type-derived initialization
/// arms it (the block that copies type fields to the instance), as do the
/// constructor (`0x006F30D6`, [`Self::default`]) and the `TechnoClass::Limbo`
/// sound cleanup (reference/Steam `0x006F6C5B`). Only this module writes it,
/// for a `Turret=yes` building.
///
/// Folded into `world_hash` only while unarmed: the latch retains control
/// history that no other folded field reproduces. It does not indicate
/// successful playback. The armed default folds nothing so an object that
/// never turned keeps its prior hash stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct TurretRotateLatch {
    armed: bool,
}

impl Default for TurretRotateLatch {
    /// The constructor arms it (`0x006F30D6`).
    fn default() -> Self {
        Self { armed: true }
    }
}

impl TurretRotateLatch {
    /// Armed: the next rotating visit requests the loop.
    pub(crate) const fn is_armed(self) -> bool {
        self.armed
    }

    /// A still visit's re-arm after its release, and Limbo's (`0x006F6C5B`).
    fn arm(&mut self) {
        self.armed = true;
    }

    /// A rotating visit that requested the loop.
    fn disarm(&mut self) {
        self.armed = false;
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, armed: bool) {
        self.armed = armed;
    }
}

/// `BuildingClass::Update`'s sample block (`0x0043FCC7..0x0043FCF9`):
/// whether this building's own turret facing is rotating at this frame.
/// Non-building callers return `false`, following the instruction-reading
/// evidence described above; their execution is outside the native corpus.
pub(crate) fn sample_building_turret_rotation(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Structure {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    object.has_turret
        && entities
            .body_facing(id)
            .is_some_and(|facing| facing.is_rotating(binary_frame))
}

/// `TechnoClass::AI_Update`'s turret block (`0x006F9FA9..0x006FA04F`) for
/// one structure visit, with the sample `BuildingClass::Update` stored for
/// it. `sample` false is the ordinary idle frame.
///
/// The sample arrives as an argument rather than being recomputed here
/// because native freezes it before `TemporalClass::Update` and before this
/// frame's own aim: by the time the block runs, `body_facing` may already
/// hold a newer aim, and only the earlier value decides the edge.
///
/// The block's second gate is the type's `Turret` byte, so a type without
/// it never reaches the handle at all.
pub(crate) fn visit_turret_rotate_sound(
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
    sample: bool,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some((has_turret, armed)) = entities.get_in_hot_slot(id).and_then(|(slot, entity)| {
        let object = interner.object_type(entity.type_ref(), rules)?;
        Some((
            object.has_turret,
            entities.turret_rotate_latch_at(slot).is_armed(),
        ))
    }) else {
        return;
    };
    if !has_turret {
        return;
    }
    if !sample {
        if !armed {
            // The prior rotating visit cleared the latch, even without playback.
            // Release any source and re-arm for the next rotating visit.
            sounds.emit(SimSoundEvent::ObjectSoundReleased {
                owner: turret_rotate_sound_owner(id),
            });
            effects.flush_sound(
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
            if let Some(latch) = entities.turret_rotate_latch_mut(id) {
                latch.arm();
            }
        }
        return;
    }
    if !armed {
        // Still turning: do not request playback again, even if no source exists.
        return;
    }
    // An armed rotating visit requests playback. Native reaches
    // StopAndClear and PlayAt whatever the type's index is, and PlayAt
    // refuses the -1 sentinel. The latch still clears on an unresolved
    // cue: it records the rotation edge, not audio admission or playback.
    let owner = turret_rotate_sound_owner(id);
    let entity = entities.get(id).expect("turret actor remains resident");
    let sound_id = interner
        .object_type(entity.type_ref(), rules)
        .and_then(|object| object.turret_rotate_sound.as_deref())
        .map(|sound| rules.sound_name(sound));
    let world = crate::sim::world::Simulation::movement_sound_world(entity);
    sounds.emit(SimSoundEvent::AnimationStopped {
        anim_id: owner,
        stop_sound_id: None,
        world,
    });
    effects.flush_sound(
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
    if let Some(sound_id) = sound_id {
        sounds.emit(SimSoundEvent::AnimationStarted {
            anim_id: owner,
            sound_id,
            world,
        });
        effects.flush_sound(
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
    if let Some(latch) = entities.turret_rotate_latch_mut(id) {
        latch.disarm();
    }
}

/// The `+0x488` release `TechnoClass::Limbo`'s sound cleanup makes, in the
/// same block that releases the Gattling report handle and re-arms the
/// latch (Release call `0x006F6C50`, latch write `0x006F6C5B`). An
/// unarmed latch requires cleanup even if no source was accepted or Load
/// reconstructed an empty handle; an armed latch needs no release event.
pub(crate) fn turret_rotate_sound_limbo(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    effects: &mut FrameEffects<'_>,
    rules: &RuleSet,
) {
    if !crate::sim::world::Simulation::turret_rotate_loop_live(&*substrate, id) {
        return;
    }
    sounds.emit(SimSoundEvent::ObjectSoundReleased {
        owner: turret_rotate_sound_owner(id),
    });
    effects.flush_sound(
        || {
            client_world(
                session,
                interner,
                houses,
                alliances,
                fog,
                terrain,
                &substrate.entities,
                &*sounds,
                super_weapons,
            )
        },
        rules,
    );
    if let Some(latch) = substrate.entities.turret_rotate_latch_mut(id) {
        latch.arm();
    }
}

impl Simulation {
    // This queries the control latch, not whether the audio owner has a source.
    fn turret_rotate_loop_live(substrate: &ObjectSubstrate, id: u64) -> bool {
        substrate
            .entities
            .turret_rotate_latch(id)
            .is_some_and(|latch| !latch.is_armed())
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "turret_rotate_sound_tests.rs"]
mod tests;

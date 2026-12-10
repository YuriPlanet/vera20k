//! A Techno's flash countdown (`TechnoClass+0xF0`). Its native writers: the
//! elite promotion (`EliteFlashTimer`, `0x006FA0DC`); `TechnoClass::Flash`
//! (`0x006F9DFC`), which `ObjectClass::ReceiveDamage`'s heal branch also
//! reaches (`0x005F5486`, `Flash(7)`); a building's Flash (vt+0x148,
//! `0x00456E00`, from a C4 plant); team script action 50 (`0x006E9D0A`);
//! `TeamClass::Flash_Members` (`0x006EF5FB`); and
//! `TActionClass::FlashBuildingsOfType` (`0x006E45CB`). The heal flash and
//! the MegaMission event's order-target flash (`0x004C739F`) reach vt+0x148
//! through [`Simulation::flash_object`]. ToggleRepair447091 reuses the
//! Building Flash owner for a local repair start.
//! The shared late TechnoAI
//! slot steps it (`0x004CC770`, called at `0x006FAC4D`). Presentation reads
//! its phase bit; there is no separate flash clock.

/// The signed native flash dword `TechnoClass+0xF0`, owned by this module.
/// Each writer's value is kept with all its bits. `+0xF4` is a parity cache
/// for drawing, not a separate gameplay timer.
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Flashing {
    frames: i32,
}

impl Flashing {
    /// The countdown's remaining frames.
    pub fn frames(&self) -> i32 {
        self.frames
    }

    /// Bit 1 of the countdown: the phase in which the object draws flashed.
    pub fn flashed(&self) -> bool {
        self.frames & 2 != 0
    }

    /// Seed the countdown, as each native writer stores its operand.
    pub fn start(&mut self, frames: i32) {
        self.frames = frames;
    }

    /// Whether [`Self::tick`] counts: any nonzero countdown.
    pub(crate) fn counting(&self) -> bool {
        self.frames != 0
    }

    /// Countdown `0x004CC770`: DEC runs for every nonzero signed dword,
    /// negative values included; zero is idle. Executed signed controls are
    /// in tools/spatial_oracle/team_creation (elite_flash rows). Returns
    /// whether it counted.
    pub(crate) fn tick(&mut self) -> bool {
        if !self.counting() {
            return false;
        }
        self.frames = self.frames.wrapping_sub(1);
        true
    }
}

impl crate::sim::world::Simulation {
    /// vt+0x148 `Flash(frames)` on a represented object. Every Foot class
    /// keeps `TechnoClass::Flash @ 0x006F9DD0`; `BuildingClass::Flash @
    /// 0x00456E00` wraps the same body and relights its slot anims
    /// ([`ObjectSubstrate::flash_building`]). TerrainClass's
    /// slot (`0x005F4370`) is an empty `RET 4`, so a terrain object needs no
    /// call.
    ///
    /// The Techno body skips the write when the object is disguised to the
    /// current player with no house behind it
    /// ([`crate::sim::game_entity::GameEntity::disguise_hides_house_from`]):
    /// a Mirage worn as terrain stays dark to an enemy that cannot see
    /// through it; a Spy always flashes.
    pub(crate) fn flash_object(
        interner: &StringInterner,
        session: &ScenarioSession,
        fog: &FogState,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        id: u64,
        frames: i32,
    ) {
        use crate::map::entities::EntityCategory;
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        match entity.category() {
            EntityCategory::Structure => {
                substrate.flash_building(id, frames, session.binary_frame());
                return;
            }
            EntityCategory::Aircraft => {}
            EntityCategory::Infantry | EntityCategory::Unit => {
                let hidden = session.current_house().is_some_and(|player| {
                    entity.disguise_hides_house_from(
                        player,
                        Some(fog),
                        Some(house_alliances),
                        interner,
                    )
                });
                if !hidden && let Some(flashing) = substrate.entities.flashing_mut(id) {
                    flashing.start(frames);
                }
                return;
            }
        }
        substrate.entities.flash_base(id, frames);
    }

    /// Phobos "Flashing Technos on selecting": the `ObjectClass_Select` hooks
    /// at `0x005F46AE`/`0x005F4718` call `Flash(SelectionFlashDuration)` for a
    /// newly selected object whose owner `IsControlledByCurrentPlayer`
    /// (`0x0050B6F0`, [`Self::house_is_human_player`]).
    /// `[AudioVisual] SelectionFlashDuration` above 0 is the only rules gate;
    /// the `[Phobos] ShowFlashOnSelecting` client switch is the caller's, so
    /// this runs only when the app has it enabled.
    ///
    /// `app::input::dispatch` calls this for the local input Select's new
    /// members and, after each frame, for its logic Selects
    /// (`LifecycleOutput::ObjectSelected`). RESIDUAL: native flashes a logic
    /// Select inside the frame, before its Selected tag event; here the owner
    /// is read after the frame. Presentation only.
    #[cfg(feature = "phobos")]
    pub fn flash_selected_for_current_player(
        &mut self,
        stable_ids: &[u64],
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        flash_selected_for_current_player(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.houses,
            stable_ids,
            rules,
        )
    }
}

/// Phobos "Flashing Technos on selecting": the `ObjectClass_Select` hooks
/// at `0x005F46AE`/`0x005F4718` call `Flash(SelectionFlashDuration)` for a
/// newly selected object whose owner `IsControlledByCurrentPlayer`
/// (`0x0050B6F0`, [`Self::house_is_human_player`]).
/// `[AudioVisual] SelectionFlashDuration` above 0 is the only rules gate;
/// the `[Phobos] ShowFlashOnSelecting` client switch is the caller's, so
/// this runs only when the app has it enabled.
///
/// `app::input::dispatch` calls this for the local input Select's new
/// members and, after each frame, for its logic Selects
/// (`LifecycleOutput::ObjectSelected`). RESIDUAL: native flashes a logic
/// Select inside the frame, before its Selected tag event; here the owner
/// is read after the frame. Presentation only.
#[cfg(feature = "phobos")]
pub fn flash_selected_for_current_player(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &crate::sim::houses::Houses,
    stable_ids: &[u64],
    rules: &crate::rules::ruleset::RuleSet,
) {
    let frames = rules.selection_flash.duration_frames;
    if frames <= 0 {
        return;
    }
    let flashing: Vec<u64> = stable_ids
        .iter()
        .copied()
        .filter(|id| {
            substrate.entities.get(*id).is_some_and(|entity| {
                crate::sim::world::house_is_human_player(session, houses, entity.owner())
            })
        })
        .collect();
    for id in flashing {
        crate::sim::world::Simulation::flash_object(
            interner,
            session,
            fog,
            alliances,
            &mut *substrate,
            id,
            frames,
        );
    }
}

impl crate::sim::world::Simulation {
    /// A client module's `FlashObject` (RFC 0001 appendix 5.4): vt+0x148
    /// `Flash(frames)` on one object, on this machine only. The countdown is
    /// presentation state outside the state hash (`world_hash::entity`),
    /// like the Phobos selection flash above.
    pub fn flash_object_locally(&mut self, id: u64, frames: i32) {
        flash_object_locally(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            id,
            frames,
        )
    }
}

/// A client module's `FlashObject` (RFC 0001 appendix 5.4): vt+0x148
/// `Flash(frames)` on one object, on this machine only. The countdown is
/// presentation state outside the state hash (`world_hash::entity`),
/// like the Phobos selection flash above.
pub fn flash_object_locally(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    id: u64,
    frames: i32,
) {
    crate::sim::world::Simulation::flash_object(
        interner,
        session,
        fog,
        alliances,
        &mut *substrate,
        id,
        frames,
    );
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "flashing_tests.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
impl Flashing {
    /// [`Self::tick`] for a fixture that steps the counter by hand.
    pub fn tick_for_test(&mut self) -> bool {
        self.tick()
    }
}

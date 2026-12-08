//! Retained UnitType ART reader and SHP animation catalog projection.
//!
//! UnitType747620 reads fixed ART on each admitted Rules body. Its frame counts,
//! current defaults and resolved start offsets survive later Rules passes. The
//! process registry owns those fields; the immutable animation catalog projects
//! them for both ordinary SHP units and voxel units drawing a terrain disguise.
//!
//! On the first ordinary read, walk starts at zero, standing follows walk and
//! firing follows standing. Explicit starts and retained offsets can change that
//! layout. Original reader/postpass controls are in `mirage_disguise.json`.
//!
//! ## Dependency rules
//! - Part of rules/ — depends only on rules/art_data, sim/animation.
//! - Does NOT depend on sim/ game logic, render/, or any game module.

use crate::rules::animation_sequence::{
    FacingSlots, FootBodyCadence, LoopMode, SequenceDef, SequenceKind, SequenceSet,
    ShpVehicleTurret,
};
use crate::rules::art_data::ArtEntry;
use crate::rules::ini_parser::IniSection;

/// UnitType7470D0/747620's retained ART layout, owned by the process-resident
/// UnitType registry. ART is fixed, but Image/Turret and current reader defaults
/// can change between reached Rules passes. The final image metadata alone
/// cannot reconstruct this state. Native controls: mirage_disguise.json.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct UnitShpReadState {
    walk_frames: i8,
    firing_frames: i8,
    standing_frames: i32,
    death_frames: i32,
    death_frame_rate: i32,
    pub facings: i32,
    start_stand_frame: i32,
    start_walk_frame: i32,
    start_firing_frame: i32,
    start_death_frame: i32,
    max_death_counter: i32,
}

impl Default for UnitShpReadState {
    fn default() -> Self {
        // Original constructor747167..7471B2. Start fields are sentinels,
        // resolved only by a reached UnitType reader, not asset installation.
        Self {
            walk_frames: 12,
            firing_frames: 0,
            standing_frames: 0,
            death_frames: 0,
            death_frame_rate: 1,
            facings: 8,
            start_stand_frame: -1,
            start_walk_frame: -1,
            start_firing_frame: -1,
            start_death_frame: -1,
            max_death_counter: -1,
        }
    }
}

impl UnitShpReadState {
    pub const fn firing_frames(&self) -> i8 {
        self.firing_frames
    }

    /// `DeathFrames=` (`+0xE20`): above zero, a lethal hit defers the Unit's
    /// death to its counter (`UnitClass::ReceiveDamage`, `0x00737DA7`).
    pub const fn death_frames(&self) -> i32 {
        self.death_frames
    }

    /// `Facings=` (`+0xE3C`), which picks the body's facing bucket
    /// (`sim::animation::shp_vehicle_facing_slot`).
    pub const fn facings(&self) -> i32 {
        self.facings
    }

    /// The first turret frame of a `Turret=yes` SHP Unit under Ares 3.0's
    /// `UnitClass_DrawSHP_FacingsB` (hook `0x0073CD01`, Ares.dll
    /// `0x10048150`, resuming at `0x0073CD06`): `WalkFrames * Facings` of the
    /// actual type (`+0xE5C`, `+0xE3C`) in place of the stock
    /// `WalkFrames * 8` ([`ShpVehicleTurret`]). `None` past the atlas's
    /// frame numbering.
    pub fn ares_turret_start_frame(&self) -> Option<u16> {
        u16::try_from(i32::from(self.walk_frames).wrapping_mul(self.facings)).ok()
    }

    /// `MaxDeathCounter=` (`+0xE38`), the count `UnitClass::AI` ends it at.
    pub const fn max_death_counter(&self) -> i32 {
        self.max_death_counter
    }

    pub(crate) const fn death_layout(
        &self,
    ) -> crate::rules::animation_sequence::ShpVehicleDeathFrames {
        crate::rules::animation_sequence::ShpVehicleDeathFrames::new(
            self.start_death_frame,
            self.death_frames,
            self.death_frame_rate,
        )
    }

    pub fn read_pass(&mut self, art: &IniSection, has_turret: bool) {
        // Original7477F1/74780F store AL, with each signed byte as its
        // ReadInteger default. These are not nonnegative u16 frame counts.
        self.walk_frames = art.read_int("WalkFrames", i32::from(self.walk_frames)) as i8;
        self.firing_frames = art.read_int("FiringFrames", i32::from(self.firing_frames)) as i8;
        if self.firing_frames > 0 {
            self.standing_frames = 1;
        }
        self.standing_frames = art.read_int("StandingFrames", self.standing_frames);
        self.death_frames = art.read_int("DeathFrames", self.death_frames);
        self.death_frame_rate = art.read_int("DeathFrameRate", self.death_frame_rate).max(1);
        // Original747930..74795C changes the current default, not the value
        // used on every other pass. A later turret can therefore retain1.
        if self.firing_frames == 0 && !has_turret {
            self.facings = 1;
        }
        self.facings = art.read_int("Facings", self.facings);

        // Original747967..747A11 fills only the -1 sentinels. All arithmetic
        // is wrapping signed dword arithmetic, before exact Start* reads.
        if self.start_walk_frame == -1 {
            self.start_walk_frame = 0;
        }
        if self.start_stand_frame == -1 {
            self.start_stand_frame = if self.standing_frames == 0 {
                self.start_walk_frame
            } else {
                i32::from(self.walk_frames).wrapping_mul(self.facings)
            };
        }
        if self.start_firing_frame == -1 {
            self.start_firing_frame = if self.firing_frames == 0 {
                self.start_stand_frame
            } else {
                i32::from(self.walk_frames)
                    .wrapping_add(self.standing_frames)
                    .wrapping_mul(self.facings)
            };
        }
        if self.start_death_frame == -1 {
            self.start_death_frame = if self.death_frames == 0 {
                -1
            } else {
                i32::from(self.firing_frames)
                    .wrapping_add(i32::from(self.walk_frames))
                    .wrapping_add(1)
                    .wrapping_mul(self.facings)
            };
            self.max_death_counter = self.start_death_frame.wrapping_add(self.death_frames);
        }
        self.start_stand_frame = art.read_int("StartStandFrame", self.start_stand_frame);
        self.start_walk_frame = art.read_int("StartWalkFrame", self.start_walk_frame);
        self.start_firing_frame = art.read_int("StartFiringFrame", self.start_firing_frame);
        self.start_death_frame = art.read_int("StartDeathFrame", self.start_death_frame);
        self.max_death_counter = art.read_int("MaxDeathCounter", self.max_death_counter);
    }
}

/// Frames per facing the unit type constructor installs before art.ini is read.
/// An entry that declares `FiringFrames=` but no `WalkFrames=` still gets a walk
/// block of this size, which shifts the start of every block after it.
const DEFAULT_WALK_FRAMES: u16 = 12;

/// Standing frames a firing-capable body gets when art.ini declares none.
///
/// The unit type's constructor seeds `StandingFrames` to 0, but its INI reader
/// raises it to 1 for any body with `FiringFrames > 0` *before* using it as the
/// `StandingFrames=` default. No stock art section declares the key, so every
/// SHP vehicle that can fire carries this one-frame block — and it is what makes
/// the retail frame layouts come out exactly contiguous.
fn implicit_standing_frames(firing_frames: u16) -> u16 {
    if firing_frames > 0 { 1 } else { 0 }
}

/// Project a retained Unit layout into the existing immutable frame catalog.
///
/// Unit callers supply the process registry's state. `None` preserves the
/// existing Aircraft metadata projection, whose reader is outside this chain.
/// Stock DLPH/DRON/SQD retain their ordinary walk/stand/fire blocks, while MGTK's
/// actual UnitType layout also serves its observer-selected terrain image.
pub fn build_shp_vehicle_sequences(
    art: &ArtEntry,
    cadence: FootBodyCadence,
    retained: Option<&UnitShpReadState>,
    has_turret: bool,
) -> SequenceSet {
    let mut set = SequenceSet::new();
    set.set_shp_vehicle_cadence(cadence);
    if let Some(retained) = retained {
        set.set_shp_vehicle_death(retained.death_layout());
    }
    let (
        facings,
        walk_frames,
        firing_frames,
        standing_frames,
        start_walk_frame,
        start_stand_frame,
        start_firing_frame,
    ) = if let Some(retained) = retained {
        let (
            Ok(facings),
            Ok(walk),
            Ok(fire),
            Ok(stand),
            Ok(start_walk),
            Ok(start_stand),
            Ok(start_fire),
        ) = (
            u8::try_from(retained.facings),
            u16::try_from(retained.walk_frames),
            u16::try_from(retained.firing_frames),
            u16::try_from(retained.standing_frames),
            u16::try_from(retained.start_walk_frame),
            u16::try_from(retained.start_stand_frame),
            u16::try_from(retained.start_firing_frame),
        )
        else {
            // The native reader retains signed/wide authored values exactly.
            // This existing u16 atlas projection cannot represent arbitrary
            // negative/wide layouts; do not silently clamp them into a valid
            // unrelated frame. Those non-stock layouts are not this corpus's
            // rendering claim. The raw state still participates in rules hash.
            return set;
        };
        (
            facings,
            walk,
            fire,
            stand,
            start_walk,
            start_stand,
            start_fire,
        )
    } else {
        // Preserve the existing Aircraft metadata projection. Unit callers
        // always supply their process-resident state; an asset bind cannot
        // execute a second UnitType ReadINI or reset retained start offsets.
        let facings = art.shp_facings.max(1);
        let walk = art.walk_frames.unwrap_or(DEFAULT_WALK_FRAMES);
        let fire = art.firing_frames.unwrap_or(0);
        let stand = art
            .standing_frames
            .unwrap_or_else(|| implicit_standing_frames(fire));
        // The unit reader's defaults (`0x00747967..0x00747A11`) are dword
        // products; one past `u16` is a layout this projection cannot
        // represent, so it is refused like the retained path above.
        let start_stand = if stand > 0 {
            walk.checked_mul(u16::from(facings))
        } else {
            Some(0)
        };
        let start_fire = if fire > 0 {
            walk.checked_add(stand)
                .and_then(|frames| frames.checked_mul(u16::from(facings)))
        } else {
            start_stand
        };
        let (Some(start_stand), Some(start_fire)) = (start_stand, start_fire) else {
            return set;
        };
        (facings, walk, fire, stand, 0, start_stand, start_fire)
    };

    set.set_shp_vehicle_fire(crate::rules::animation_sequence::ShpVehicleFireFrames::new(
        i32::from(start_firing_frame),
        i32::from(firing_frames),
    ));
    if walk_frames > 0 {
        set.insert(
            SequenceKind::Walk,
            SequenceDef {
                start_frame: start_walk_frame,
                frame_count: walk_frames,
                facings,
                facing_multiplier: walk_frames,
                // UnitClass SHP bodies do not use SequenceDef's relative
                // elapsed-frame clock. Foot's absolute body counter owns it.
                frame_delay: 1,
                normalized: false,
                completion_facing: None,
                loop_mode: LoopMode::Loop,
                facing_slots: FacingSlots::VehicleOctant,
            },
        );
    }

    // A body with no standing block at all (only reachable when it also cannot
    // fire) has its idle draw fall back to the *walk* block, holding the first
    // walk image of the current facing.
    let (stand_count, stand_stride, stand_start): (u16, u16, u16) = if standing_frames > 0 {
        (standing_frames, standing_frames, start_stand_frame)
    } else {
        // Unit73C6E9..73C71D uses StartWalkFrame when StandFrames is zero,
        // even if an authored StartStandFrame differs from its default.
        (1, walk_frames, start_walk_frame)
    };
    set.insert(
        SequenceKind::Stand,
        SequenceDef {
            start_frame: stand_start,
            frame_count: stand_count,
            facings,
            facing_multiplier: stand_stride,
            frame_delay: 1,
            normalized: false,
            completion_facing: None,
            loop_mode: LoopMode::Loop,
            facing_slots: FacingSlots::VehicleOctant,
        },
    );

    if firing_frames > 0 {
        set.insert(
            SequenceKind::Attack,
            SequenceDef {
                start_frame: start_firing_frame,
                frame_count: firing_frames,
                facings,
                facing_multiplier: firing_frames,
                // Unit741421/7363C9's retained countdown owns Unit drawing,
                // one image per two steps. Aircraft's separate metadata-only
                // projection retains its previous unverified cadence.
                frame_delay: if retained.is_some() { 2 } else { 1 },
                normalized: false,
                completion_facing: None,
                loop_mode: LoopMode::TransitionTo(SequenceKind::Stand),
                facing_slots: FacingSlots::VehicleOctant,
            },
        );
    }

    // A `Turret=yes` SHP Unit draws its turret from the body SHP at
    // `WalkFrames * 8` (UnitClass SHP draw `0x0073CCF7..0x0073CD03`: the
    // signed `WalkFrames` byte at UnitType `+0xE5C` times a literal 8, plus
    // the heading frame). `Facings`, `StartWalkFrame` and the standing and
    // firing blocks do not move it in stock; Ares' draw reads `Facings`
    // instead of the 8 (`UnitShpReadState::ares_turret_start_frame`).
    // `WalkFrames=22` starts it at 176.
    if has_turret {
        let start = u32::from(walk_frames).wrapping_mul(8);
        if let Ok(start_frame) = u16::try_from(start) {
            set.set_shp_vehicle_turret(ShpVehicleTurret {
                start_frame,
                facings: crate::rules::art_data::SHP_TURRET_FACING_FRAMES,
            });
        }
    }

    set
}

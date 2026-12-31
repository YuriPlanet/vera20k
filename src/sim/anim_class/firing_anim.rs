//! Phobos `AnimExt::UpdateAsFiringAnim` (`Ext/Anim/Body.cpp:72-105`): a
//! firing anim (`Weapon.Anim=`) whose weapon resolved `Anim.Update=yes`
//! follows its owner's facing and muzzle on every AI visit.
//!
//! The hook point is Phobos' `AnimClass_AI_Early` (`0x423B95`,
//! `Ext/Anim/Hooks.cpp:14-34`), before the HideIfNoOre rewrite VERA already
//! models in `ai.rs`. Native `TechnoClass::GetFLH @ 0x006F3AD0` (and the
//! `BuildingClass @ 0x00453840` / `InfantryClass @ 0x00523250` overrides) has
//! one VERA owner, [`fire_coordinate`].

use super::object::anim_owner_world_coords;
use super::{AnimId, AnimStore, AnimWorldCoord};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon::is_occupied;
use crate::sim::combat::fire_coord::{FireSource, fire_coordinate};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::util::direction_tables::ares_facing_bucket;

/// The five `AnimExt` fields Phobos adds for the feature
/// (`Ext/Anim/Body.h:36-40`): a firing-anim's weapon, its `Fire_At` weapon
/// index and burst index, and the last facing and owner coordinate it moved
/// to. Its constructor zeroes them all (`Ext/Anim/Body.h:57-61`); `None` on
/// the anim means `FiringAnim_Weapon` is null and the update returns before
/// reading anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct FiringAnimTracking {
    /// `FiringAnim_Weapon`: the WeaponType whose `Anim=` list selects the
    /// type. VERA holds the interned section id (`SimFireEvent::weapon_id`).
    pub(super) weapon: InternedId,
    /// `FiringAnim_WeaponIndex`: the `Fire_At` weapon index (`+0xC` arg),
    /// which the update hands to `GetFLH`.
    pub(super) weapon_index: i32,
    /// `FiringAnim_BurstIndex`: `CurrentBurstIndex` at the hook, restored
    /// around the update's `GetFLH` call so the FLH picks the same burst
    /// mirror.
    pub(super) burst_index: i32,
    /// `FiringAnim_LastFacing`: the last 16-bit `DirStruct` raw word applied,
    /// zero in a fresh extension object.
    pub(super) last_facing: u16,
    /// `FiringAnim_LastCoords`: the last owner coordinate applied, zero in a
    /// fresh extension object.
    pub(super) last_coords: [i32; 3],
}

/// Phobos `AnimExt::UpdateAsFiringAnim` (`Ext/Anim/Body.cpp:72-105`),
/// called from the `AnimClass_AI_Early` hook (`0x423B95`) for an anim
/// that carries firing-anim tracking.
///
/// - A facing change stores `LastFacing` and replaces the type with
///   `GetItemForDirection(weapon.Anim, facing)`
///   (`Utilities/GeneralUtils.h:66-93`, the same bucket as
///   [`ares_facing_bucket`]); frame, bounds and timers are not touched,
///   so a `Next=` switch is overwritten back — the documented conflict.
/// - A facing change or an owner coordinate change stores `LastCoords`,
///   puts `FiringAnim_BurstIndex` back around
///   `GetFLH(FiringAnim_WeaponIndex, CoordStruct::Empty)` and sets the
///   anim's stored (owner-relative) coordinate to `FLH - owner`.
///
/// Returns the new anim type when the type changed, so the visit can
/// re-read the type's runtime config.
///
/// Residuals:
/// - `GetRealFacing`: VERA's body facing (`PrimaryFacing.Current()`), the
///   same reading its firing paths use. A Jumpjet's locomotion facing is
///   not consulted.
/// - `GetRenderCoords`: the shared owner centre
///   ([`anim_owner_world_coords`], `GetCoords`), the coordinate
///   `SetOwnerObject` subtracted, so the relative write and the owner's
///   absolute position agree.
pub(super) fn update_as_firing_anim(
    entities: &EntityStore,
    anims: &mut AnimStore,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    rules: &RuleSet,
) -> Option<InternedId> {
    let (tracking, owner_id) = {
        let anim = anims.get(id)?;
        (anim.firing_anim?, anim.owner_entity?)
    };
    let frame = session.binary_frame();
    // `pThis->OwnerObject` must be a Techno (`AbstractFlags::Techno`):
    // VERA's entity store holds Techno objects only, so a terrain owner
    // (never stored here) and a bullet owner are both excluded already.
    let (owner, row) = entities.get_with_hot(owner_id)?;
    let facing = row.body_facing().current(frame);
    let coords = {
        let centre = anim_owner_world_coords(owner, row.status().on_bridge(), resolved_terrain);
        [centre.x, centre.y, centre.z]
    };
    let facing_changed = facing != tracking.last_facing;
    let new_type = if facing_changed {
        interner
            .weapon_type(tracking.weapon, rules)
            .and_then(|weapon| {
                let count = u32::try_from(weapon.anim.len()).unwrap_or(u32::MAX);
                let index = usize::try_from(ares_facing_bucket(count, facing)).ok()?;
                weapon.anim.get(index)
            })
            // Phobos' null check on the fetched element: a name whose
            // ART section does not exist leaves the type alone.
            .filter(|name| rules.art().anim_runtime_config(name).is_some())
            .map(|name| interner.intern(name))
    } else {
        None
    };
    let new_attached_position = new_type.map(|type_id| {
        if rules.phobos() {
            interner.anim_type_config(type_id, rules).map_or(
                crate::rules::art_data::AttachedAnimPosition::Default,
                |config| config.phobos_attached_anim_position,
            )
        } else {
            crate::rules::art_data::AttachedAnimPosition::Default
        }
    });
    let next_location = if facing_changed || coords != tracking.last_coords {
        // Phobos stores LastFacing and swaps Type before calling GetFLH;
        // with no owner type in the rules there is no GetFLH to ask, so
        // the facing/type update is kept and only the position is left
        // unchanged.
        interner.object_type(owner.type_ref(), rules).map(|obj| {
            let mut source =
                FireSource::of_entity(owner, row.body_facing(), row.attack_target().target());
            if owner.category().is_structure() && is_occupied(entities, owner, obj) {
                // `BuildingClass::GetFLH` (`0x00453840`) reads the live
                // firing port (`+0x69C`) on the occupied arm.
                source.garrison_fire_index = Some(
                    entities
                        .passenger_role(owner.stable_id())
                        .occupants()
                        .fire_index(),
                );
            }
            let flh = fire_coordinate(
                entities,
                interner,
                terrain_objects,
                resolved_terrain,
                frame,
                rules,
                &source,
                obj,
                tracking.weapon_index,
                tracking.burst_index,
                Default::default(),
            )
            .coord;
            AnimWorldCoord {
                x: flh.x.wrapping_sub(coords[0]),
                y: flh.y.wrapping_sub(coords[1]),
                z: flh.z.wrapping_sub(coords[2]),
            }
        })
    } else {
        None
    };
    {
        let anim = anims.get_mut(id)?;
        let tracking = anim.firing_anim.as_mut()?;
        if facing_changed {
            tracking.last_facing = facing;
        }
        if let Some(new_type) = new_type {
            anim.type_id = new_type;
            if let Some(position) = new_attached_position {
                anim.phobos_attached_position = position;
            }
        }
        if let Some(location) = next_location {
            tracking.last_coords = coords;
            anim.world_coord = location;
        }
    }
    if new_type.is_some() {
        // A new type is a new atlas/look key.
        anims.note_look(id);
    }
    new_type
}

impl super::AnimObject {
    /// Phobos `0x6FF42B` hook (`Ext/Anim/Hooks.cpp:724-744`): arm firing-anim
    /// tracking on a freshly constructed muzzle anim. All five extension
    /// fields are zeroed by the extension's constructor and only the first
    /// three are stored here; `LastFacing`/`LastCoords` keep their zeros.
    pub(crate) fn track_firing_anim(
        &mut self,
        weapon: InternedId,
        weapon_index: i32,
        burst_index: i32,
    ) {
        self.firing_anim = Some(FiringAnimTracking {
            weapon,
            weapon_index,
            burst_index,
            last_facing: 0,
            last_coords: [0; 3],
        });
    }
}

//! Cell483480's ordered ground-list Object+FC contact callbacks.
//!
//! Techno703850 dispatches StartUncloaking(false); Terrain5F4310 returns.
//! Callers include Walk75BBAE and Drive/Ship code1. The list's next link is
//! read after each receiver, with no alive, ownership or category admission.
//! Native executable controls: tools/spatial_oracle/walk_prehead_response.

use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::cell_objects;
use crate::sim::world::next_cell_object;
use crate::sim::world::techno_ai_cloak::emit_configured_cloak_sound;

pub(super) fn uncloak_contacts_at_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    cell: (i16, i16),
    rules: &RuleSet,
) -> Result<(), String> {
    let native = terrain
        .ok_or("cell contact requires map cells")?
        .native_cell_identity(cell);
    uncloak_cell_contacts(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        sounds,
        terrain,
        binary_frame,
        native,
        rules,
    )
}

pub(super) fn uncloak_cell_contacts(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    cell: NativeCellIdentity,
    rules: &RuleSet,
) -> Result<(), String> {
    let at = terrain
        .ok_or("cell contact requires map cells")?
        .native_cell_coord(cell);
    #[cfg(test)]
    super::fresh_oracle_seam::observe_live(
        super::fresh_oracle_seam::FreshCallRecord::UncloakContacts { cell: at },
    );
    let mut next = cell_objects(
        &substrate.occupancy,
        terrain_objects,
        (at.0 as u16, at.1 as u16),
        MovementLayer::Ground,
    )
    .next();
    while let Some(member) = next {
        if let CellObjectMember::Entity(id) = member {
            let actor = substrate
                .entities
                .get(id)
                .ok_or("cell contact has retired receiver")?;
            if actor.cloak.is_some() {
                let object = interner
                    .object_type(actor.type_ref(), rules)
                    .ok_or("cell contact lacks TechnoType")?;
                let (speed, stages) = (
                    object.cloaking_speed,
                    object.cloaking_stages(rules.general.cloaking_stages),
                );
                // Cell483480 calls the ground-list receiver+FC
                // (Techno703850, a plain `StartUncloaking(0)` wrapper),
                // then loads its next link. Walk75BBAE and Drive/Ship
                // code1 share this owner.
                let now = binary_frame as i32;
                let result = substrate
                    .entities
                    .get_mut(id)
                    .ok_or("cell contact has retired receiver")?
                    .cloak
                    .as_mut()
                    .expect("same contact receiver")
                    .start_uncloaking(now, speed, stages, false);
                if result.play_sound {
                    let object = substrate
                        .entities
                        .get(id)
                        .and_then(|actor| interner.object_type(actor.type_ref(), rules));
                    emit_configured_cloak_sound(&*substrate, &mut *sounds, id, rules, object, true);
                }
            }
        }
        //48348D reads +30 only after the synchronous+FC returned.
        next = next_cell_object(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.entities,
            terrain_objects,
            terrain,
            member,
        );
    }
    Ok(())
}

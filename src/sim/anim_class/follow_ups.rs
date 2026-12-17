//! What an anim's constructor or Start leaves for the world
//! ([`AnimFollowUp`]), and the world's application of it.

use super::AnimWorldCoord;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::ai::begin_chain_reaction;
use crate::sim::anim_class::ai::finish_chain_reaction;
use crate::sim::anim_class::spawn::reveal_drop_zone_from_anim;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

/// What an anim's constructor or Start leaves for the world, which applies
/// it after the object turn, frame step, House, command dispatch or load-time
/// producer that made the anim ([`Simulation::apply_world_follow_ups`]).
/// Sim-scale deviation: gamemd runs each inside the constructor or Start, so
/// there it comes before the rest of the producer's turn. Leaving them lets
/// the anim's producers take the owners they use; what they change (a reveal,
/// a retired smudge object, a mineral's chain reaction) lands in the same
/// frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnimFollowUp {
    /// The DropZone type's reveal around the anim's Location (Anim ctor
    /// `0x0042264D..0x004226BF`), which gamemd runs before Start.
    RevealDropZone(AnimWorldCoord),
    /// The UnInit of the smudge object an anim's Middle placed
    /// (`SmudgeClass` ctor `0x006B4A50`), which gamemd runs right after its
    /// Mark and Place.
    RetireSmudge(u64),
    /// Start's mineral tail (`AnimClass::Start 0x00424D5F..0x00424EF3`), at
    /// the anim's GetCoords and stored Location as Start read them.
    ChainReaction {
        coord: AnimWorldCoord,
        location: AnimWorldCoord,
    },
}

impl Simulation {
    /// Apply one thing an anim left for the world ([`AnimFollowUp`]), from
    /// [`Simulation::apply_world_follow_ups`]. A mod's invalid Tiberium Image
    /// stops that chain reaction alone.
    pub(crate) fn apply_anim_follow_up(
        &mut self,
        follow_up: AnimFollowUp,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        match follow_up {
            AnimFollowUp::RevealDropZone(location) => reveal_drop_zone_from_anim(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &mut self.reveal_viewers,
                self.map.resolved_terrain.as_ref(),
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                rules,
                location,
            ),
            AnimFollowUp::RetireSmudge(id) => {
                self.uninit_with_context(id, UninitContext::new(rules))
            }
            AnimFollowUp::ChainReaction { coord, location } => {
                match begin_chain_reaction(
                    self.playfield_bounds(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    coord,
                    location,
                    rules,
                    Some(&self.houses),
                ) {
                    Ok(Some(reaction)) => {
                        // RESIDUAL: Start returns nothing, so the bridge-change
                        // flag is dropped and a bridge hit here skips that
                        // frame's bridge art refresh; only a
                        // TiberiumExplosionDamage above retail's 0 reaches it.
                        if let Some((warhead, warhead_ref)) = reaction.warhead {
                            crate::sim::combat::world_receiver::apply_area_damage(
                                self,
                                rules,
                                Some(rules.overlay_registry()),
                                reaction.coord,
                                reaction.damage,
                                warhead,
                                false,
                                (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
                                frame_effects,
                            );
                        }
                        finish_chain_reaction(
                            self.playfield_bounds(),
                            &self.substrate.entities,
                            &self.interner,
                            &mut self.map,
                            reaction.cell,
                            rules,
                        );
                    }
                    Ok(None) => {}
                    Err(error) => {
                        log::warn!("Anim.Start mineral chain reaction stopped: {error}");
                    }
                }
            }
        }
    }
}

//! What an anim's constructor or Start leaves for the world
//! ([`AnimFollowUp`]), and the world's application of it.

use super::AnimWorldCoord;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

/// What an anim's constructor or Start leaves for the world, which applies
/// it after the object turn, frame step, House, command dispatch or load-time
/// producer that made the anim ([`Simulation::apply_anim_follow_ups`]).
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
    /// Apply what the anims left for the world ([`AnimFollowUp`]), in the
    /// order they left it. What applying one leaves, such as the Start of an
    /// anim its chain reaction spawned, applies right after it and before the
    /// next, as gamemd nests it in that one's tail; there it runs mid-tail,
    /// here after the tail (sim-scale deviation, reached only by a mod whose
    /// chain reaction spawns another). A mod's invalid Tiberium Image stops
    /// that chain reaction alone.
    pub(crate) fn apply_anim_follow_ups(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut pending = std::collections::VecDeque::from(self.substrate.anims.take_follow_ups());
        while let Some(follow_up) = pending.pop_front() {
            match follow_up {
                AnimFollowUp::RevealDropZone(location) => {
                    self.reveal_drop_zone_from_anim(rules, location)
                }
                AnimFollowUp::RetireSmudge(id) => {
                    self.uninit_with_context(id, UninitContext::new(rules))
                }
                AnimFollowUp::ChainReaction { coord, location } => {
                    if let Err(error) =
                        self.apply_chain_reaction(coord, location, rules, frame_effects)
                    {
                        log::warn!("Anim.Start mineral chain reaction stopped: {error}");
                    }
                }
            }
            for nested in self.substrate.anims.take_follow_ups().into_iter().rev() {
                pending.push_front(nested);
            }
        }
    }
}
